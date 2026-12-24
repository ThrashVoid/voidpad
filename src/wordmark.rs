//! The word "VoidPad" from the logo, as outlines. Traced from the logo image, so
//! it stays sharp at any size and needs no font.

#[cfg(test)]
pub const WIDTH: f32 = 5535.0;
pub const HEIGHT: f32 = 1233.0;

/// "Void", in ink.
pub const VOID: &str = concat!(
    "M0 156L236 156L523 825L811 156L1047 156L643 1084L404 1084M1380 338C1618 338 1780 492 1780 719",
    "C1780 945 1618 1099 1380 1099C1143 1099 981 945 981 719C981 492 1143 338 1380 338M1380 520",
    "C1277 520 1191 610 1191 719C1191 827 1277 917 1380 917C1484 917 1570 827 1570 719C1570 610 1484 520 1380 520",
    "M1881 354L2091 354L2091 1084L1881 1084M1986 20C2053 20 2108 74 2108 142C2108 209 2053 264 1986 264",
    "C1918 264 1864 209 1864 142C1864 74 1918 20 1986 20M2542 338C2742 338 2891 501 2891 719",
    "C2891 937 2742 1100 2542 1100C2343 1100 2193 937 2193 719C2193 501 2343 338 2542 338M2597 520",
    "C2494 520 2405 612 2405 718C2405 824 2494 916 2597 916C2700 916 2789 824 2789 718C2789 612 2700 520 2597 520",
    "M2783 82L2996 82L2996 1084L2783 1084",
);

/// The blue tile behind "Pad".
pub const TILE: &str = concat!(
    "M3386 0L5289 0C5430 0 5535 105 5535 246L5535 987C5535 1128 5430 1233 5289 1233L3386 1233",
    "C3245 1233 3140 1128 3140 987L3140 246C3140 105 3245 0 3386 0",
);

/// "Pad", in white on the tile.
pub const PAD: &str = concat!(
    "M3385 225L3700 225C3860 225 3995 317 3995 501C3995 685 3860 777 3700 777L3547 777L3547 1015L3385 1015",
    "M3547 359L3547 644L3676 644C3736 644 3835 626 3835 502C3835 378 3736 359 3676 359M4074 494",
    "C4178 416 4252 407 4323 407C4509 407 4586 513 4586 645L4586 1016L4441 1016L4441 950",
    "C4379 1017 4320 1028 4238 1028C4183 1028 4035 991 4035 849C4035 670 4202 657 4304 657L4433 657L4433 634",
    "C4433 587 4403 531 4296 531C4196 531 4181 589 4117 592M4433 755L4309 755C4235 755 4187 783 4187 835",
    "C4187 900 4247 916 4300 916C4378 916 4433 848 4433 816M4945 405C5098 405 5221 544 5221 718",
    "C5221 891 5098 1030 4945 1030C4792 1030 4669 891 4669 718C4669 544 4792 405 4945 405M4981 542",
    "C4888 542 4824 614 4824 718C4824 821 4888 893 4981 893C5074 893 5139 821 5139 718C5139 614 5074 542 4981 542",
    "M5134 204L5288 204L5288 1015L5134 1015",
);

/// A piece of an outline. Every outline is closed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Move((f32, f32)),
    Line((f32, f32)),
    Curve([(f32, f32); 3]),
}

/// Reads one of the outlines above.
pub fn steps(path: &str) -> Vec<Step> {
    let mut out = vec![];
    let starts: Vec<usize> = path.match_indices(['M', 'L', 'C']).map(|(i, _)| i).chain([path.len()]).collect();
    for w in starts.windows(2) {
        let n: Vec<f32> = path[w[0] + 1..w[1]].split(' ').filter_map(|v| v.parse().ok()).collect();
        out.extend(match (&path[w[0]..w[0] + 1], n.as_slice()) {
            ("M", &[x, y]) => Some(Step::Move((x, y))),
            ("L", &[x, y]) => Some(Step::Line((x, y))),
            ("C", &[a, b, c, d, e, f]) => Some(Step::Curve([(a, b), (c, d), (e, f)])),
            _ => None,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_outlines_are_complete_and_inside_their_box() {
        for path in [VOID, TILE, PAD] {
            let s = steps(path);
            assert_eq!(s.len(), path.matches(['M', 'L', 'C']).count());
            assert!(matches!(s[0], Step::Move(_)));
            let points = s.iter().flat_map(|s| match s {
                Step::Move(p) | Step::Line(p) => vec![*p],
                Step::Curve(c) => c.to_vec(),
            });
            for (x, y) in points {
                assert!((0.0..=WIDTH).contains(&x) && (0.0..=HEIGHT).contains(&y), "{x} {y}");
            }
        }
    }
}
