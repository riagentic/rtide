//! Panel sizes, as plain math: a drag's new size from where it started.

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

#[cfg(test)]
mod tests {
    use super::*;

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
