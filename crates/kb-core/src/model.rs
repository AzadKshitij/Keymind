//! The model file (.kbm) and the forward pass: a Llama-style character LM (RMSNorm, RoPE, SwiGLU, tied embeddings)
//! with int8 weights and a KV cache. Weights stay int8 in memory; each dot product widens on the fly.
use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};

/// Counts tokens run through the network. Atomic so one loaded model can be used from several threads (the
/// candidate tails of a typo fix run in parallel on the same weights).
pub struct TokensRun(AtomicU64);

impl TokensRun {
    fn new() -> TokensRun {
        TokensRun(AtomicU64::new(0))
    }
    pub fn get(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
    fn add(&self, n: u64) {
        self.0.fetch_add(n, Ordering::Relaxed);
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub layers: usize,
    pub d: usize,
    pub heads: usize,
    pub hd: usize,
    pub inter: usize,
    pub vocab: usize,
    pub ctx: usize,
    pub eps: f32,
    pub theta: f32,
}

/// The decision rules that ship with a model (tuned per model).
#[derive(Clone, Debug)]
pub struct Rules {
    pub slip_rate: f64,
    pub far_odds: f64,
    pub fix_at: f64,
    pub min_gain: f64,
    pub whole_words: bool,
    pub listed_words: bool,
    pub min_fix_letters: usize,
}

impl Default for Rules {
    fn default() -> Self {
        Rules { slip_rate: 0.01, far_odds: 0.03, fix_at: 0.9, min_gain: 0.0, whole_words: false, listed_words: true, min_fix_letters: 2 }
    }
}

/// An int8 matrix in the file: `rows x cols`, row-major (HF [out, in] layout), one scale for the whole tensor.
#[derive(Clone, Copy, Debug)]
struct Mat {
    off: usize,
    rows: usize,
    cols: usize,
    scale: f32,
}

struct Layer {
    ln1: Vec<f32>,
    q: Mat,
    k: Mat,
    v: Mat,
    o: Mat,
    ln2: Vec<f32>,
    gate: Mat,
    up: Mat,
    down: Mat,
}

pub struct Model {
    pub cfg: Config,
    buf: Cow<'static, [u8]>,
    embed: Mat,
    layers: Vec<Layer>,
    norm: Vec<f32>,
    cos: Vec<f32>, // [ctx][hd/2]
    sin: Vec<f32>,
    avx2: bool,
    /// tokens pushed through the network since creation (for cost accounting)
    pub tokens_run: TokensRun,
}

/// Keys and values of the positions already processed, for every layer: `[layer][cap][d]`.
#[derive(Clone)]
pub struct State {
    k: Vec<f32>,
    v: Vec<f32>,
    pub len: usize,
    cap: usize,
    d: usize,
}

impl State {
    pub fn new(cfg: &Config, cap: usize) -> State {
        State { k: vec![0.0; cfg.layers * cap * cfg.d], v: vec![0.0; cfg.layers * cap * cfg.d], len: 0, cap, d: cfg.d }
    }
    pub fn cap(&self) -> usize {
        self.cap
    }
    pub fn truncate(&mut self, len: usize) {
        self.len = self.len.min(len);
    }
    /// A copy holding the first `len` positions, with room for `cap` positions.
    pub fn fork(&self, cap: usize) -> State {
        let mut s = State { k: vec![0.0; self.k.len() / self.cap * cap], v: vec![0.0; self.v.len() / self.cap * cap], len: self.len, cap, d: self.d };
        let n = self.len * self.d;
        let layers = self.k.len() / (self.cap * self.d);
        for l in 0..layers {
            let (src, dst) = (l * self.cap * self.d, l * cap * self.d);
            s.k[dst..dst + n].copy_from_slice(&self.k[src..src + n]);
            s.v[dst..dst + n].copy_from_slice(&self.v[src..src + n]);
        }
        s
    }
}

/// Which logits `forward` returns.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Out {
    None,
    Last,
    All,
}

struct Reader<'a> {
    b: &'a [u8],
    p: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.p + n > self.b.len() {
            return Err("model file is truncated".into());
        }
        let s = &self.b[self.p..self.p + n];
        self.p += n;
        Ok(s)
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn f64(&mut self) -> Result<f64, String> {
        Ok(f64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
}

pub struct Loaded {
    pub model: Model,
    pub rules: Rules,
    /// the word list as stored in the file (one word per line)
    pub words: String,
}

/// Sum of eight lane accumulators in a fixed order, so every kernel below gives bit-identical results.
#[inline(always)]
fn reduce8(acc: &[f32; 8]) -> f32 {
    ((acc[0] + acc[4]) + (acc[1] + acc[5])) + ((acc[2] + acc[6]) + (acc[3] + acc[7]))
}

/// out[t][r] = scale * dot(W[r], x[t]) for one block of rows. The row length is a multiple of 8. Four tokens at a
/// time share one widening of the int8 row. No fused multiply-add and a fixed summation order: the plain, the AVX2
/// and the 1-token and 4-token paths all produce the same bits.
#[inline(always)]
fn matmul_body(w: &[u8], rows: usize, cols: usize, scale: f32, x: &[f32], t: usize, out: &mut [f32]) {
    for r in 0..rows {
        let row = &w[r * cols..(r + 1) * cols];
        let mut ti = 0;
        while ti + 4 <= t {
            let xs = &x[ti * cols..(ti + 4) * cols];
            let mut acc = [[0f32; 8]; 4];
            for (j, wc) in row.chunks_exact(8).enumerate() {
                let mut wf = [0f32; 8];
                for i in 0..8 {
                    wf[i] = (wc[i] as i8) as f32;
                }
                for k in 0..4 {
                    let xk = &xs[k * cols + j * 8..k * cols + j * 8 + 8];
                    for i in 0..8 {
                        acc[k][i] += wf[i] * xk[i];
                    }
                }
            }
            for k in 0..4 {
                out[(ti + k) * rows + r] = reduce8(&acc[k]) * scale;
            }
            ti += 4;
        }
        while ti < t {
            let xk = &x[ti * cols..(ti + 1) * cols];
            let mut acc = [0f32; 8];
            for (wc, xc) in row.chunks_exact(8).zip(xk.chunks_exact(8)) {
                for i in 0..8 {
                    acc[i] += ((wc[i] as i8) as f32) * xc[i];
                }
            }
            out[ti * rows + r] = reduce8(&acc) * scale;
            ti += 1;
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn matmul_avx2(w: &[u8], rows: usize, cols: usize, scale: f32, x: &[f32], t: usize, out: &mut [f32]) {
    matmul_body(w, rows, cols, scale, x, t, out)
}

fn has_avx2() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::arch::is_x86_feature_detected!("avx2")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

fn rms(x: &[f32], g: &[f32], eps: f32, out: &mut [f32]) {
    let d = g.len();
    for (xr, orow) in x.chunks_exact(d).zip(out.chunks_exact_mut(d)) {
        let ms = xr.iter().map(|v| v * v).sum::<f32>() / d as f32;
        let r = 1.0 / (ms + eps).sqrt();
        for i in 0..d {
            orow[i] = xr[i] * r * g[i];
        }
    }
}

pub fn softmax(lg: &[f32]) -> Vec<f32> {
    let m = lg.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
    let mut e: Vec<f32> = lg.iter().map(|v| (v - m).exp()).collect();
    let s: f32 = e.iter().sum();
    for v in &mut e {
        *v /= s;
    }
    e
}

impl Model {
    /// Parse a .kbm buffer (see tools/convert/export_kbm.py). A `&'static [u8]` (for example `include_bytes!`) is used in place,
    /// without copying; an owned buffer is kept as it is.
    pub fn load(buf: impl Into<Cow<'static, [u8]>>) -> Result<Loaded, String> {
        let buf: Cow<'static, [u8]> = buf.into();
        let mut r = Reader { b: &buf, p: 0 };
        if r.take(4)? != b"KBM1" {
            return Err("not a KBM1 file".into());
        }
        if r.u32()? != 1 {
            return Err("unsupported KBM version".into());
        }
        let mut n = [0usize; 7];
        for v in &mut n {
            *v = r.u32()? as usize;
        }
        let eps = r.f32()?;
        let theta = r.f32()?;
        let cfg = Config { layers: n[0], d: n[1], heads: n[2], hd: n[3], inter: n[4], vocab: n[5], ctx: n[6], eps, theta };
        if cfg.heads * cfg.hd != cfg.d || cfg.hd % 2 != 0 || cfg.d % 8 != 0 || cfg.inter % 8 != 0 {
            return Err("unsupported model shape".into());
        }
        let rules = Rules {
            slip_rate: r.f64()?,
            far_odds: r.f64()?,
            fix_at: r.f64()?,
            min_gain: r.f64()?,
            whole_words: false,
            listed_words: false,
            min_fix_letters: 0,
        };
        let flags = r.u32()?;
        let rules = Rules { whole_words: flags & 1 != 0, listed_words: flags & 2 != 0, min_fix_letters: r.u32()? as usize, ..rules };
        let wl = r.u32()? as usize;
        let words = String::from_utf8(r.take(wl)?.to_vec()).map_err(|e| e.to_string())?;

        let mut mat = |rows: usize, cols: usize| -> Result<Mat, String> {
            let scale = r.f32()?;
            let off = r.p;
            r.take(rows * cols)?;
            Ok(Mat { off, rows, cols, scale })
        };
        let vec_of = |m: Mat| -> Vec<f32> { buf[m.off..m.off + m.rows * m.cols].iter().map(|&b| (b as i8) as f32 * m.scale).collect() };
        let embed = mat(cfg.vocab, cfg.d)?;
        let mut layers = Vec::with_capacity(cfg.layers);
        for _ in 0..cfg.layers {
            let ln1 = vec_of(mat(1, cfg.d)?);
            let (q, k, v, o) = (mat(cfg.d, cfg.d)?, mat(cfg.d, cfg.d)?, mat(cfg.d, cfg.d)?, mat(cfg.d, cfg.d)?);
            let ln2 = vec_of(mat(1, cfg.d)?);
            let (gate, up, down) = (mat(cfg.inter, cfg.d)?, mat(cfg.inter, cfg.d)?, mat(cfg.d, cfg.inter)?);
            layers.push(Layer { ln1, q, k, v, o, ln2, gate, up, down });
        }
        let norm = vec_of(mat(1, cfg.d)?);

        // RoPE tables, computed in f32 like the reference
        let half = cfg.hd / 2;
        let mut cos = vec![0f32; cfg.ctx * half];
        let mut sin = vec![0f32; cfg.ctx * half];
        for i in 0..half {
            let inv = 1.0f32 / theta.powf((2 * i) as f32 / cfg.hd as f32);
            for p in 0..cfg.ctx {
                let a = p as f32 * inv;
                cos[p * half + i] = a.cos();
                sin[p * half + i] = a.sin();
            }
        }
        let model = Model { cfg, buf, embed, layers, norm, cos, sin, avx2: has_avx2(), tokens_run: TokensRun::new() };
        Ok(Loaded { model, rules, words })
    }

    pub fn n_params(&self) -> usize {
        let c = &self.cfg;
        c.vocab * c.d + c.layers * (4 * c.d * c.d + 3 * c.d * c.inter + 2 * c.d) + c.d
    }

    fn rows(&self, m: &Mat) -> &[u8] {
        &self.buf[m.off..m.off + m.rows * m.cols]
    }

    /// out[t][r] = scale * dot(W[r], x[t]); the weights are read once for all `t` tokens.
    fn matmul(&self, m: &Mat, x: &[f32], t: usize, out: &mut [f32]) {
        let w = self.rows(m);
        assert!(m.cols % 8 == 0 && x.len() >= t * m.cols && out.len() >= t * m.rows);
        #[cfg(target_arch = "x86_64")]
        if self.avx2 {
            // SAFETY: only reached when the CPU reports AVX2 (checked once at load).
            return unsafe { matmul_avx2(w, m.rows, m.cols, m.scale, x, t, out) };
        }
        matmul_body(w, m.rows, m.cols, m.scale, x, t, out)
    }

    /// Run `toks` through the network. They are appended to `tail` (positions `base.len + tail.len ..`); `base` is an
    /// optional shared prefix whose keys and values are only read. Returns the logits as requested by `out`.
    pub fn forward(&self, base: Option<&State>, tail: &mut State, toks: &[u8], out: Out) -> Vec<f32> {
        let c = &self.cfg;
        let (d, hd, heads, t) = (c.d, c.hd, c.heads, toks.len());
        let nb = base.map_or(0, |b| b.len);
        let n0 = tail.len;
        assert!(nb + n0 + t <= c.ctx && n0 + t <= tail.cap, "sequence too long for the context or the state");
        self.tokens_run.add(t as u64);
        if t == 0 {
            return Vec::new();
        }
        let mut x = vec![0f32; t * d];
        let emb = self.rows(&self.embed);
        for (ti, &tok) in toks.iter().enumerate() {
            let row = &emb[tok as usize * d..(tok as usize + 1) * d];
            for i in 0..d {
                x[ti * d + i] = (row[i] as i8) as f32 * self.embed.scale;
            }
        }
        let (mut h, mut q, mut k, mut v, mut a) = (vec![0f32; t * d], vec![0f32; t * d], vec![0f32; t * d], vec![0f32; t * d], vec![0f32; t * d]);
        let mut gate = vec![0f32; t * c.inter];
        let mut up = vec![0f32; t * c.inter];
        let mut tmp = vec![0f32; t * d];
        let half = hd / 2;
        let inv_sqrt = (hd as f64).sqrt() as f32;
        let mut sc = vec![0f32; c.ctx];

        for (l, ly) in self.layers.iter().enumerate() {
            rms(&x, &ly.ln1, c.eps, &mut h);
            self.matmul(&ly.q, &h, t, &mut q);
            self.matmul(&ly.k, &h, t, &mut k);
            self.matmul(&ly.v, &h, t, &mut v);
            for ti in 0..t {
                let p = nb + n0 + ti;
                let (cs, sn) = (&self.cos[p * half..(p + 1) * half], &self.sin[p * half..(p + 1) * half]);
                for hh in 0..heads {
                    let o = ti * d + hh * hd;
                    for i in 0..half {
                        let (q1, q2) = (q[o + i], q[o + half + i]);
                        q[o + i] = q1 * cs[i] - q2 * sn[i];
                        q[o + half + i] = q2 * cs[i] + q1 * sn[i];
                        let (k1, k2) = (k[o + i], k[o + half + i]);
                        k[o + i] = k1 * cs[i] - k2 * sn[i];
                        k[o + half + i] = k2 * cs[i] + k1 * sn[i];
                    }
                }
                let dst = (l * tail.cap + n0 + ti) * d;
                tail.k[dst..dst + d].copy_from_slice(&k[ti * d..(ti + 1) * d]);
                tail.v[dst..dst + d].copy_from_slice(&v[ti * d..(ti + 1) * d]);
            }
            // attention of every new token over all earlier positions (shared prefix first, then the tail)
            for ti in 0..t {
                let p = nb + n0 + ti;
                for hh in 0..heads {
                    let qo = ti * d + hh * hd;
                    let qv = &q[qo..qo + hd];
                    let mut mx = f32::NEG_INFINITY;
                    for j in 0..=p {
                        let kv = match base {
                            Some(b) if j < nb => &b.k[(l * b.cap + j) * d + hh * hd..][..hd],
                            _ => &tail.k[(l * tail.cap + (j - nb)) * d + hh * hd..][..hd],
                        };
                        let mut s = 0f32;
                        for i in 0..hd {
                            s += qv[i] * kv[i];
                        }
                        let s = s / inv_sqrt;
                        sc[j] = s;
                        if s > mx {
                            mx = s;
                        }
                    }
                    let mut z = 0f32;
                    for s in &mut sc[..=p] {
                        *s = (*s - mx).exp();
                        z += *s;
                    }
                    let ao = &mut a[qo..qo + hd];
                    ao.fill(0.0);
                    for j in 0..=p {
                        let vv = match base {
                            Some(b) if j < nb => &b.v[(l * b.cap + j) * d + hh * hd..][..hd],
                            _ => &tail.v[(l * tail.cap + (j - nb)) * d + hh * hd..][..hd],
                        };
                        let w = sc[j] / z;
                        for i in 0..hd {
                            ao[i] += w * vv[i];
                        }
                    }
                }
            }
            self.matmul(&ly.o, &a, t, &mut tmp);
            for i in 0..t * d {
                x[i] += tmp[i];
            }
            rms(&x, &ly.ln2, c.eps, &mut h);
            self.matmul(&ly.gate, &h, t, &mut gate);
            self.matmul(&ly.up, &h, t, &mut up);
            for i in 0..t * c.inter {
                let g = gate[i];
                gate[i] = (g / (1.0 + (-g).exp())) * up[i];
            }
            self.matmul(&ly.down, &gate, t, &mut tmp);
            for i in 0..t * d {
                x[i] += tmp[i];
            }
        }
        tail.len += t;

        let rows: &[f32] = match out {
            Out::None => return Vec::new(),
            Out::Last => &x[(t - 1) * d..],
            Out::All => &x[..],
        };
        let nrows = rows.len() / d;
        let mut hn = vec![0f32; nrows * d];
        rms(rows, &self.norm, c.eps, &mut hn);
        let mut logits = vec![0f32; nrows * c.vocab];
        self.matmul(&self.embed, &hn, nrows, &mut logits);
        logits
    }
}
