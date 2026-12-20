//! The look of Keymind: colours ([`theme`]), data the widgets show ([`model`]), widgets ([`widgets`]) and
//! whole pages ([`pages`]). No engine and no window system in here, so `kb-gallery` can show every part on its own and
//! the app can use the same parts.

pub mod model;
pub mod pages;
pub mod theme;
pub mod widgets;

pub use model::*;
pub use theme::{Palette, Tokens, apply, setup_fonts};
