//! Standard Soccar pitch constants (Unreal units, uu). Documented in
//! `docs_rl/replay_stats.md`. Blue (team 0) defends the goal at `-y`.

/// Side walls at `x = ±SIDE_WALL_X`.
pub const SIDE_WALL_X: f32 = 4096.0;
/// Back walls at `y = ±BACK_WALL_Y`.
pub const BACK_WALL_Y: f32 = 5120.0;
/// Corner walls are the planes `|x| + |y| = CORNER`.
pub const CORNER: f32 = 8064.0;
pub const CEILING_Z: f32 = 2044.0;
/// Boundary between the thirds of the pitch (along y).
pub const THIRD_Y: f32 = BACK_WALL_Y / 3.0;

/// A car resting on the floor sits at z ≈ 17; below this it is grounded.
pub const GROUND_Z: f32 = 30.0;
/// Within this distance of a wall plane (and above `GROUND_Z`) a car
/// counts as on the wall.
pub const WALL_MARGIN: f32 = 120.0;
/// Speed at which a car becomes supersonic (uu/s).
pub const SUPERSONIC: f32 = 2200.0;

/// Replicated boost is a byte: 255 = 100 %.
pub const BOOST_MAX: f32 = 255.0;
/// A big pad gives 100 %, a small one 12 %.
pub const BIG_PAD_GAIN: f32 = BOOST_MAX;
pub const SMALL_PAD_GAIN: f32 = 0.12 * BOOST_MAX;
/// Boost at or above this counts as full (one byte of rounding).
pub const FULL_BOOST: u8 = 254;
/// A pickup is matched to the nearest pad within this distance (the car
/// position is the last one replicated, so it can lag a little).
pub const PAD_MATCH_RADIUS: f32 = 500.0;

/// Heatmap grid over the pitch (cells of 512 uu).
pub const HEAT_COLS: usize = 16;
pub const HEAT_ROWS: usize = 20;

/// The 6 big pads (x, y).
pub const BIG_PADS: [[f32; 2]; 6] = [
    [-3072.0, -4096.0],
    [3072.0, -4096.0],
    [-3584.0, 0.0],
    [3584.0, 0.0],
    [-3072.0, 4096.0],
    [3072.0, 4096.0],
];

/// The 28 small pads (x, y).
pub const SMALL_PADS: [[f32; 2]; 28] = [
    [0.0, -4240.0],
    [-1792.0, -4184.0],
    [1792.0, -4184.0],
    [-940.0, -3308.0],
    [940.0, -3308.0],
    [0.0, -2816.0],
    [-3584.0, -2484.0],
    [3584.0, -2484.0],
    [-1788.0, -2300.0],
    [1788.0, -2300.0],
    [-2048.0, -1036.0],
    [0.0, -1024.0],
    [2048.0, -1036.0],
    [-1024.0, 0.0],
    [1024.0, 0.0],
    [-2048.0, 1036.0],
    [0.0, 1024.0],
    [2048.0, 1036.0],
    [-1788.0, 2300.0],
    [1788.0, 2300.0],
    [-3584.0, 2484.0],
    [3584.0, 2484.0],
    [0.0, 2816.0],
    [-940.0, 3310.0],
    [940.0, 3308.0],
    [-1792.0, 4184.0],
    [1792.0, 4184.0],
    [0.0, 4240.0],
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pad {
    Big,
    Small,
}

fn dist2(a: [f32; 2], x: f32, y: f32) -> f32 {
    (a[0] - x).powi(2) + (a[1] - y).powi(2)
}

/// Which kind of pad a car at `pos` picked up. Nearest standard pad within
/// `PAD_MATCH_RADIUS`; otherwise (non-standard map, stale position) the
/// boost gained decides: more than a small pad can give means a big one.
pub fn classify_pad(pos: [f32; 3], gained: Option<f32>) -> Pad {
    let (x, y) = (pos[0], pos[1]);
    let nearest = |pads: &[[f32; 2]]| {
        pads.iter()
            .map(|p| dist2(*p, x, y))
            .fold(f32::MAX, f32::min)
    };
    let big = nearest(&BIG_PADS);
    let small = nearest(&SMALL_PADS);
    let r2 = PAD_MATCH_RADIUS * PAD_MATCH_RADIUS;
    if big.min(small) <= r2 {
        return if big <= small { Pad::Big } else { Pad::Small };
    }
    match gained {
        Some(g) if g > SMALL_PAD_GAIN + 8.0 => Pad::Big,
        _ => Pad::Small,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Ground,
    Wall,
    Air,
}

/// Ground, wall (incl. corners and ceiling) or air, from the position.
pub fn surface(pos: [f32; 3]) -> Surface {
    let [x, y, z] = pos;
    if z < GROUND_Z {
        return Surface::Ground;
    }
    let near_side = SIDE_WALL_X - x.abs() < WALL_MARGIN;
    let near_back = BACK_WALL_Y - y.abs() < WALL_MARGIN;
    let near_corner = CORNER - (x.abs() + y.abs()) < WALL_MARGIN * std::f32::consts::SQRT_2;
    let near_ceiling = CEILING_Z - z < WALL_MARGIN;
    if near_side || near_back || near_corner || near_ceiling {
        Surface::Wall
    } else {
        Surface::Air
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Third {
    Defensive,
    Neutral,
    Offensive,
}

/// `y` seen from `team`'s side: negative = towards its own goal.
pub fn own_y(team: u8, y: f32) -> f32 {
    if team == 0 {
        y
    } else {
        -y
    }
}

pub fn third(team: u8, y: f32) -> Third {
    let y = own_y(team, y);
    if y < -THIRD_Y {
        Third::Defensive
    } else if y > THIRD_Y {
        Third::Offensive
    } else {
        Third::Neutral
    }
}

/// Heatmap cell of a position, as seen from above with blue's goal at the
/// bottom (row 0 = orange's back wall).
pub fn heat_cell(x: f32, y: f32) -> usize {
    let col = ((x + SIDE_WALL_X) / (2.0 * SIDE_WALL_X) * HEAT_COLS as f32).floor();
    let row = ((BACK_WALL_Y - y) / (2.0 * BACK_WALL_Y) * HEAT_ROWS as f32).floor();
    let col = (col.max(0.0) as usize).min(HEAT_COLS - 1);
    let row = (row.max(0.0) as usize).min(HEAT_ROWS - 1);
    row * HEAT_COLS + col
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pads_by_position_then_by_gain() {
        assert_eq!(classify_pad([3000.0, 4050.0, 17.0], None), Pad::Big);
        assert_eq!(classify_pad([0.0, 1000.0, 17.0], None), Pad::Small);
        // Far from any pad: the gain decides.
        assert_eq!(classify_pad([0.0, -5000.0, 500.0], Some(200.0)), Pad::Big);
        assert_eq!(classify_pad([0.0, -5000.0, 500.0], Some(30.0)), Pad::Small);
        assert_eq!(classify_pad([f32::MAX; 3], None), Pad::Small);
    }

    #[test]
    fn surfaces() {
        assert_eq!(surface([0.0, 0.0, 17.0]), Surface::Ground);
        assert_eq!(surface([0.0, 0.0, 600.0]), Surface::Air);
        assert_eq!(surface([4080.0, 0.0, 600.0]), Surface::Wall);
        assert_eq!(surface([0.0, -5100.0, 300.0]), Surface::Wall);
        assert_eq!(surface([3500.0, 4500.0, 400.0]), Surface::Wall);
        assert_eq!(surface([0.0, 0.0, 2030.0]), Surface::Wall);
    }

    #[test]
    fn thirds_follow_the_team_side() {
        assert_eq!(third(0, -3000.0), Third::Defensive);
        assert_eq!(third(1, -3000.0), Third::Offensive);
        assert_eq!(third(1, 0.0), Third::Neutral);
    }

    #[test]
    fn heat_cells_cover_the_pitch() {
        assert_eq!(heat_cell(-4096.0, 5120.0), 0);
        assert_eq!(heat_cell(4096.0, -5120.0), HEAT_COLS * HEAT_ROWS - 1);
        assert_eq!(heat_cell(-99999.0, 0.0) % HEAT_COLS, 0);
    }
}
