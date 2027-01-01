//! What the glass does to what is behind it. The extension does all of it in one go, so an effect is only the
//! numbers it needs.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effect {
    /// 1 leaves colours as they are.
    pub saturation: f32,
    /// How far things are smeared, in pixels; 0 not at all. The edge is hard: nothing transparent creeps in.
    pub sigma: f32,
}

impl Effect {
    pub fn blur(sigma: f32) -> Effect {
        Effect { saturation: 1.0, sigma }
    }
    pub fn saturation(amount: f32) -> Effect {
        Effect { saturation: amount, sigma: 0.0 }
    }
}
