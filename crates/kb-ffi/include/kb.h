/* C interface to the keyboard engine (kb-core). UTF-8 everywhere.
 *
 * A handle is not thread-safe: use one handle from one thread at a time.
 *
 * Text results are written to `out` (NUL-terminated) and the return value is their length in bytes, like snprintf:
 * if it is >= cap the result was cut and `cap` was too small. Negative returns:
 *   KB_NONE  (-1)  nothing to offer (complete) / no such thing
 *   KB_ERROR (-2)  bad argument (NULL, invalid UTF-8) or an internal failure; the handle stays usable
 */
#ifndef KB_H
#define KB_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define KB_NONE (-1)
#define KB_ERROR (-2)

typedef struct KbHandle KbHandle;

/* Load a .kbm model file. NULL on failure. */
KbHandle *kb_open(const char *model_path);
/* Load a .kbm model from memory (the bytes are copied). NULL on failure. */
KbHandle *kb_open_memory(const uint8_t *data, size_t len);
void kb_close(KbHandle *h);

/* The text to offer after `ctx`, to be typed or shown as ghost text. KB_NONE if the keyboard would stay quiet. */
int32_t kb_complete(KbHandle *h, const char *ctx, char *out, size_t cap);
/* Ranked alternatives for the same place, best first, one per line ("\n"); `beam` is the search width (6 is good). */
int32_t kb_complete_options(KbHandle *h, const char *ctx, uint32_t beam, char *out, size_t cap);
/* The word to use in place of the last word of `ctx` (the word itself when no fix is worth it). Call it when a
   space has just ended a word. */
int32_t kb_fix(KbHandle *h, const char *ctx, char *out, size_t cap);
/* Up to three most likely next letters, most likely first, as a plain string such as "rtg". */
int32_t kb_next_letters(KbHandle *h, const char *ctx, char *out, size_t cap);

/* Personal word list: report a word the user committed (1 if it was just learned, else 0), add or remove one by hand,
   and save / restore the list as text. Listed words are never autocorrected and can be completed. */
int32_t kb_observe(KbHandle *h, const char *word);
int32_t kb_teach(KbHandle *h, const char *word);
int32_t kb_forget(KbHandle *h, const char *word);
/* Add a seed list: words separated by whitespace (for example romanised Hindi). */
int32_t kb_set_seed(KbHandle *h, const char *words);
int32_t kb_lexicon_save(KbHandle *h, char *out, size_t cap);
int32_t kb_lexicon_load(KbHandle *h, const char *text);

#ifdef __cplusplus
}
#endif
#endif
