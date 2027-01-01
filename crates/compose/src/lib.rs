//! The drawing side of the shell. Containers live in the system compositor, which animates
//! them on its own; what is inside them is painted with cairo and pango only when it changes.
pub mod comp;
pub mod effect;
pub mod fonts;
pub mod gfx;
pub mod glass;
pub mod glyphs;
pub mod painter;
pub mod parts;
pub mod play;
pub mod thumbs;

pub use gfx::{Gfx, Layer};
pub use glass::{Backdrop, Glass, GlassStyle, Shape, Under};
pub use painter::{Align, Bitmap, Painter, TextStyle};
pub use thumbs::{Coming, Path, Thumbs};
