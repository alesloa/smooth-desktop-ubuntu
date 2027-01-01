//! The style sheet of the window.
use smooth_kit::theme::{css, Pal};

pub fn sheet(p: &Pal) -> String {
    let (line, hover, active, off, field, dim) = (css(p.line), css(p.hover), css(p.active), css(p.off), css(p.field.mix(p.text, if p.dark { 0.09 } else { 0.0 })), css(p.dim));
    format!(
        "
.smooth .band {{ min-height: 51px; border-bottom: 1px solid {line}; padding: 0 12px 0 20px; }}
.smooth .band .name {{ font-size: 21px; }}
.smooth .band entry {{ background: {field}; border-radius: 10px; padding: 0 34px 0 12px; }}
.smooth .band button {{ background: transparent; padding: 0 10px; min-height: 32px; min-width: 12px; border-radius: 10px; }}
.smooth .band button:hover {{ background: {active}; }}
.smooth .band button:disabled {{ color: {off}; }}
.smooth .band button.clear {{ min-width: 24px; min-height: 24px; padding: 0; margin-right: 4px; color: {dim}; }}
.smooth .band button.clear:hover {{ background: {hover}; }}
@keyframes smooth-come {{ from {{ opacity: 0; transform: translateY(10px); }} to {{ opacity: 1; transform: none; }} }}
.smooth .come {{ animation: smooth-come 180ms cubic-bezier(0.2, 0.8, 0.2, 1); }}
.smooth text.log {{ font-family: monospace; font-size: 12px; background: {field}; color: {text}; padding: 8px; }}
.smooth .log {{ background: {field}; border-radius: 8px; }}
.smooth checkbutton {{ outline: none; box-shadow: none; }}
.smooth check {{ background: {field}; color: {on}; border: none; box-shadow: none; border-radius: 4px; }}
.smooth check:checked {{ background: {accent}; }}
.smooth checkbutton:focus-visible check {{ box-shadow: 0 0 0 2px {off}; }}
",
        text = css(p.text),
        accent = css(p.accent),
        on = css(p.on_accent)
    )
}
