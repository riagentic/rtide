//! The window's look as plain functions: panel sizes (a drag's new size
//! from where it started) and the kit's colors keyed to the chosen theme.

/// What a handle resizes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edge {
    Left,
    Right,
    Output,
}

/// Each edge's size until the person drags it: left, right, output (px).
pub const DEFAULT: [u32; 3] = [250, 300, 230];

/// The size to show: the saved one, or the default when none is saved (0).
pub fn size(saved: u32, edge: Edge) -> u32 {
    if saved == 0 { DEFAULT[edge as usize] } else { saved }
}

/// The size after the pointer moved from `from` to `now` (px along the
/// drag's axis), kept to what leaves every panel usable. The left panel
/// grows to the right; the right panel and the output grow towards the editor.
pub fn dragged(edge: Edge, start: u32, from: f64, now: f64) -> u32 {
    let d = now - from;
    let (v, lo, hi) = match edge {
        Edge::Left => (f64::from(start) + d, 160.0, 600.0),
        Edge::Right => (f64::from(start) - d, 200.0, 640.0),
        Edge::Output => (f64::from(start) - d, 60.0, 900.0),
    };
    v.clamp(lo, hi).round() as u32
}

/// aio's color tokens (`tokens`: its light `:root` block, then its
/// `prefers-color-scheme: dark` one) keyed to the page's `data-theme`
/// instead of the system's scheme. Outside aio's layer, so they win, and
/// the kit's own widgets follow the theme the person chose.
pub fn theme_tokens(tokens: &str) -> String {
    let block = |from: usize| {
        let open = tokens[from..].find(":root{").map(|i| from + i + ":root{".len())?;
        let close = tokens[open..].find('}').map(|i| open + i)?;
        Some(tokens[open..close].trim().to_string())
    };
    let dark_at = tokens.find("prefers-color-scheme: dark").or_else(|| tokens.find("prefers-color-scheme:dark"));
    match (block(0), dark_at.and_then(block)) {
        (Some(light), Some(dark)) => format!(":root[data-theme=\"light\"]{{{light}}}\n:root[data-theme=\"dark\"]{{{dark}}}\n"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kits_colors_follow_the_chosen_theme() {
        let t = "@layer aio {\n:root{\n  --aio-bg:#fff;\n  --aio-text:#111;\n}\n@media (prefers-color-scheme: dark){:root{\n  --aio-bg:#111;\n  --aio-text:#eee;\n}}\n}";
        assert_eq!(
            theme_tokens(t),
            ":root[data-theme=\"light\"]{--aio-bg:#fff;\n  --aio-text:#111;}\n:root[data-theme=\"dark\"]{--aio-bg:#111;\n  --aio-text:#eee;}\n"
        );
        assert_eq!(theme_tokens(":root{--a:1}"), "", "no dark block: nothing to key");
        let real = theme_tokens(&aio::kit::theme::tokens_css(aio::kit::theme::hue("rtide"), false));
        assert!(real.contains(":root[data-theme=\"dark\"]{--aio-") && real.contains("--aio-surface:"), "{real}");
    }

    #[test]
    fn a_drag_follows_the_pointer_within_bounds() {
        assert_eq!(dragged(Edge::Left, 250, 250.0, 300.0), 300);
        assert_eq!(dragged(Edge::Right, 300, 900.0, 850.0), 350, "dragged left: wider");
        assert_eq!(dragged(Edge::Output, 230, 500.0, 400.0), 330, "dragged up: taller");
        assert_eq!(dragged(Edge::Left, 250, 250.0, -900.0), 160);
        assert_eq!(dragged(Edge::Output, 230, 500.0, -9000.0), 900);
        assert_eq!((size(0, Edge::Right), size(420, Edge::Right)), (300, 420));
    }
}
