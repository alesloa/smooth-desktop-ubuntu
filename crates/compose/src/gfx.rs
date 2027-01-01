//! What the whole process shares for painting, and surfaces to paint on.
use crate::comp::*;
use crate::painter::{Painter, Shared};
use cairo::{Format, ImageSurface};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Painting happens on the processor, into main memory: a page is a few milliseconds of work, once, and every
/// movement after that belongs to the compositor.
pub struct Gfx {
    pub compositor: Compositor,
    pub shared: Rc<Shared>,
}

/// Runs `draw` on empty pixels, premultiplied BGRA.
pub(crate) fn onto(w: u32, h: u32, draw: impl FnOnce(&cairo::Context)) -> Result<Vec<u8>> {
    let wrong = |e: cairo::Error| Error(format!("cannot paint {w}×{h} pixels: {e}"));
    let mut px = vec![0u8; w as usize * h as usize * 4];
    // The surface writes into `px` and is gone before anybody else gets to see that.
    let s = unsafe { ImageSurface::create_for_data_unsafe(px.as_mut_ptr(), Format::ARgb32, w as i32, h as i32, w as i32 * 4) }.map_err(wrong)?;
    let cr = cairo::Context::new(&s).map_err(wrong)?;
    draw(&cr);
    let end = cr.status();
    drop(cr);
    s.finish();
    end.map_err(wrong)?;
    Ok(px)
}
fn painted(shared: &Shared, w: u32, h: u32, scale: f32, size: (f32, f32), draw: impl FnOnce(&mut Painter)) -> Result<Vec<u8>> {
    onto(w, h, |cr| {
        cr.scale(scale as f64, scale as f64);
        draw(&mut Painter::new(cr, shared, scale, size));
    })
}

impl Gfx {
    pub fn new() -> Result<Rc<Gfx>> {
        Ok(Rc::new(Gfx { compositor: Compositor::new()?, shared: Rc::new(Self::fonts()?) }))
    }
    /// Only what is needed to measure text.
    pub fn fonts() -> Result<Shared> {
        Ok(Shared::new())
    }
    /// Call when the display changes or painting fails. Returns true when everything must be repainted, which never
    /// happens: nobody takes main memory away.
    pub fn recover(&self) -> bool {
        false
    }
    /// Give back memory kept for speed; called when nothing is open.
    pub fn trim(&self) {
        self.shared.trim();
    }
    pub fn layer(self: &Rc<Self>) -> Result<Layer> {
        Ok(Layer { visual: self.compositor.CreateSpriteVisual()?, brush: self.compositor.CreateSurfaceBrush()?, gfx: self.clone(), surface: RefCell::new(None), painted: Cell::new(false) })
    }
    /// Paint into memory instead of on screen. Pixels are premultiplied BGRA.
    pub fn offscreen(&self, w: u32, h: u32, scale: f32, draw: impl FnOnce(&mut Painter)) -> Result<Vec<u8>> {
        painted(&self.shared, w, h, scale, (w as f32 / scale, h as f32 / scale), draw)
    }
}

/// A piece of painted content: one visual, one surface.
pub struct Layer {
    pub visual: SpriteVisual,
    brush: CompositionSurfaceBrush,
    gfx: Rc<Gfx>,
    surface: RefCell<Option<CompositionDrawingSurface>>,
    painted: Cell<bool>,
}

impl Layer {
    /// Paint `w`×`h` DIPs at `scale`.
    pub fn paint(&self, w: f32, h: f32, scale: f32, draw: impl FnOnce(&mut Painter)) -> Result<()> {
        let px = ((w * scale).ceil().max(1.0), (h * scale).ceil().max(1.0));
        let mut slot = self.surface.borrow_mut();
        if slot.is_none() {
            let s = self.gfx.compositor.CreateDrawingSurface()?;
            self.brush.SetSurface(&s)?;
            self.brush.SetStretch(CompositionStretch::None)?;
            self.visual.SetBrush(&self.brush)?;
            *slot = Some(s);
        }
        self.visual.SetSize(Vector2 { X: px.0, Y: px.1 })?;
        // The pixels go on to the compositor as they are, so keeping them for the next time would mean copying them.
        let bgra = painted(&self.gfx.shared, px.0 as u32, px.1 as u32, scale, (w, h), draw)?;
        slot.as_ref().unwrap().Draw(px.0 as u32, px.1 as u32, bgra)?;
        self.painted.set(true);
        Ok(())
    }
    /// Pixels that scale with the visual, for things that get magnified.
    pub fn stretch(&self) -> Result<()> {
        self.brush.SetStretch(CompositionStretch::Fill)
    }
    /// Nothing has been painted here yet.
    pub fn stale(&self) -> bool {
        !self.painted.get()
    }
    pub fn brush(&self) -> &CompositionSurfaceBrush {
        &self.brush
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrong_sizes_are_an_error_and_not_the_end() {
        let gfx = Gfx::new().unwrap();
        assert!(gfx.offscreen(40_000, 1, 1.0, |_| ()).is_err());
        assert_eq!(gfx.offscreen(2, 3, 1.0, |p| assert_eq!(p.size, (2.0, 3.0))).unwrap(), [0; 24]);
    }
    #[test]
    fn a_layer_is_stale_until_it_was_painted() {
        let l = Gfx::new().unwrap().layer().unwrap();
        assert!(l.stale());
        let mut seen = (0.0, 0.0);
        l.paint(10.2, 4.0, 1.25, |p| seen = p.size).unwrap();
        assert!(!l.stale());
        assert_eq!(seen, (10.2, 4.0));
    }
}
