//! Lucide icons (<https://lucide.dev>, ISC licence; Feather-derived parts MIT)
//! for the whole app, drawn in-house: each icon is a handful of polylines on
//! Lucide's 24 x 24 grid, scaled into a rect and stroked in the caller's
//! colour. No SVG parser, no asset files, no dependency.

use eframe::egui::{self, Color32, Painter, Pos2, Rect, Shape, Stroke, pos2};

/// The icons the app uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Icon {
    CircleDot,
    Play,
    Pause,
    LogIn,
    LogOut,
    Repeat,
    Lock,
    Timer,
    Headphones,
    Settings,
    Plus,
    X,
    Search,
    Folder,
    FileAudio,
    ListMusic,
    ListPlus,
    Pencil,
    Trash,
    ChevronUp,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    Funnel,
    Activity,
    Undo,
    Menu,
    Keyboard,
}

/// One drawable path on the 24 x 24 grid.
pub(crate) struct Path {
    pub(crate) points: Vec<Pos2>,
    pub(crate) closed: bool,
}

fn line(points: &[(f32, f32)]) -> Path {
    Path {
        points: points.iter().map(|&(x, y)| pos2(x, y)).collect(),
        closed: false,
    }
}

/// Points of an arc around `(cx, cy)`, angles in degrees, y pointing down.
fn arc(out: &mut Vec<Pos2>, cx: f32, cy: f32, r: f32, from: f32, to: f32) {
    let steps = (((to - from).abs() / 15.0).ceil() as usize).max(2);
    for i in 0..=steps {
        let a = (from + (to - from) * i as f32 / steps as f32).to_radians();
        out.push(pos2(cx + r * a.cos(), cy + r * a.sin()));
    }
}

fn circle(cx: f32, cy: f32, r: f32) -> Path {
    let mut points = Vec::new();
    arc(&mut points, cx, cy, r, 0.0, 345.0);
    Path {
        points,
        closed: true,
    }
}

fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Path {
    let mut points = Vec::new();
    arc(&mut points, x + w - r, y + r, r, -90.0, 0.0);
    arc(&mut points, x + w - r, y + h - r, r, 0.0, 90.0);
    arc(&mut points, x + r, y + h - r, r, 90.0, 180.0);
    arc(&mut points, x + r, y + r, r, 180.0, 270.0);
    Path {
        points,
        closed: true,
    }
}

fn folder() -> Path {
    let mut points = Vec::new();
    arc(&mut points, 20.0, 18.0, 2.0, 0.0, 90.0);
    arc(&mut points, 4.0, 18.0, 2.0, 90.0, 180.0);
    arc(&mut points, 4.0, 5.0, 2.0, 180.0, 270.0);
    points.extend([pos2(8.0, 3.0), pos2(11.0, 6.0)]);
    arc(&mut points, 20.0, 8.0, 2.0, -90.0, 0.0);
    Path {
        points,
        closed: true,
    }
}

impl Icon {
    /// The icon's paths on Lucide's 24 x 24 grid.
    pub(crate) fn paths(self) -> Vec<Path> {
        match self {
            Icon::CircleDot => vec![circle(12.0, 12.0, 10.0), circle(12.0, 12.0, 1.0)],
            Icon::Play => vec![Path {
                points: vec![pos2(6.0, 3.0), pos2(20.0, 12.0), pos2(6.0, 21.0)],
                closed: true,
            }],
            Icon::Pause => vec![
                rounded_rect(14.0, 3.0, 5.0, 18.0, 1.0),
                rounded_rect(5.0, 3.0, 5.0, 18.0, 1.0),
            ],
            Icon::LogIn => {
                let mut bracket = vec![pos2(15.0, 3.0), pos2(19.0, 3.0)];
                arc(&mut bracket, 19.0, 5.0, 2.0, -90.0, 0.0);
                arc(&mut bracket, 19.0, 19.0, 2.0, 0.0, 90.0);
                bracket.push(pos2(15.0, 21.0));
                vec![
                    Path {
                        points: bracket,
                        closed: false,
                    },
                    line(&[(10.0, 17.0), (15.0, 12.0), (10.0, 7.0)]),
                    line(&[(15.0, 12.0), (3.0, 12.0)]),
                ]
            }
            Icon::LogOut => {
                let mut bracket = vec![pos2(9.0, 21.0), pos2(5.0, 21.0)];
                arc(&mut bracket, 5.0, 19.0, 2.0, 90.0, 180.0);
                arc(&mut bracket, 5.0, 5.0, 2.0, 180.0, 270.0);
                bracket.push(pos2(9.0, 3.0));
                vec![
                    Path {
                        points: bracket,
                        closed: false,
                    },
                    line(&[(16.0, 17.0), (21.0, 12.0), (16.0, 7.0)]),
                    line(&[(21.0, 12.0), (9.0, 12.0)]),
                ]
            }
            Icon::Repeat => {
                let mut upper = vec![pos2(3.0, 11.0)];
                arc(&mut upper, 7.0, 10.0, 4.0, 180.0, 270.0);
                upper.push(pos2(21.0, 6.0));
                let mut lower = vec![pos2(21.0, 13.0)];
                arc(&mut lower, 17.0, 14.0, 4.0, 0.0, 90.0);
                lower.push(pos2(3.0, 18.0));
                vec![
                    line(&[(17.0, 2.0), (21.0, 6.0), (17.0, 10.0)]),
                    Path {
                        points: upper,
                        closed: false,
                    },
                    line(&[(7.0, 22.0), (3.0, 18.0), (7.0, 14.0)]),
                    Path {
                        points: lower,
                        closed: false,
                    },
                ]
            }
            Icon::Lock => {
                let mut shackle = vec![pos2(7.0, 11.0), pos2(7.0, 7.0)];
                arc(&mut shackle, 12.0, 7.0, 5.0, 180.0, 360.0);
                shackle.push(pos2(17.0, 11.0));
                vec![
                    rounded_rect(3.0, 11.0, 18.0, 11.0, 2.0),
                    Path {
                        points: shackle,
                        closed: false,
                    },
                ]
            }
            Icon::Headphones => {
                let mut p = vec![pos2(3.0, 14.0), pos2(6.0, 14.0)];
                arc(&mut p, 6.0, 16.0, 2.0, -90.0, 0.0);
                p.push(pos2(8.0, 19.0));
                arc(&mut p, 6.0, 19.0, 2.0, 0.0, 90.0);
                p.push(pos2(5.0, 21.0));
                arc(&mut p, 5.0, 19.0, 2.0, 90.0, 180.0);
                p.push(pos2(3.0, 12.0));
                arc(&mut p, 12.0, 12.0, 9.0, 180.0, 360.0);
                p.push(pos2(21.0, 19.0));
                arc(&mut p, 19.0, 19.0, 2.0, 0.0, 90.0);
                p.push(pos2(18.0, 21.0));
                arc(&mut p, 18.0, 19.0, 2.0, 90.0, 180.0);
                p.push(pos2(16.0, 16.0));
                arc(&mut p, 18.0, 16.0, 2.0, 180.0, 270.0);
                p.push(pos2(21.0, 14.0));
                vec![Path {
                    points: p,
                    closed: false,
                }]
            }
            Icon::Settings => {
                // Lucide "settings": a six-lobed cog around a hub.
                let cog = (0..72)
                    .map(|k| {
                        let a = (k as f32 * 5.0).to_radians();
                        let r = 8.3 + 1.2 * (6.0 * a).cos();
                        pos2(12.0 + r * a.cos(), 12.0 + r * a.sin())
                    })
                    .collect();
                vec![
                    Path {
                        points: cog,
                        closed: true,
                    },
                    circle(12.0, 12.0, 3.0),
                ]
            }
            Icon::Plus => vec![
                line(&[(5.0, 12.0), (19.0, 12.0)]),
                line(&[(12.0, 5.0), (12.0, 19.0)]),
            ],
            Icon::X => vec![
                line(&[(18.0, 6.0), (6.0, 18.0)]),
                line(&[(6.0, 6.0), (18.0, 18.0)]),
            ],
            Icon::Search => vec![circle(11.0, 11.0, 8.0), line(&[(21.0, 21.0), (16.7, 16.7)])],
            Icon::Folder => vec![folder()],
            Icon::FileAudio => vec![
                line(&[(9.0, 18.0), (9.0, 5.0), (21.0, 3.0), (21.0, 16.0)]),
                circle(6.0, 18.0, 3.0),
                circle(18.0, 16.0, 3.0),
            ],
            Icon::ListMusic => vec![
                line(&[(3.0, 5.0), (14.0, 5.0)]),
                line(&[(3.0, 12.0), (12.0, 12.0)]),
                line(&[(3.0, 19.0), (10.0, 19.0)]),
                line(&[(20.0, 17.0), (20.0, 5.0)]),
                circle(17.0, 17.0, 3.0),
            ],
            Icon::ListPlus => vec![
                line(&[(3.0, 5.0), (16.0, 5.0)]),
                line(&[(3.0, 12.0), (12.0, 12.0)]),
                line(&[(3.0, 19.0), (12.0, 19.0)]),
                line(&[(18.0, 13.0), (18.0, 21.0)]),
                line(&[(14.0, 17.0), (22.0, 17.0)]),
            ],
            Icon::Pencil => vec![
                Path {
                    points: [
                        (17.0, 3.0),
                        (21.0, 7.0),
                        (7.5, 20.5),
                        (2.0, 22.0),
                        (3.5, 16.5),
                    ]
                    .map(|(x, y)| pos2(x, y))
                    .to_vec(),
                    closed: true,
                },
                line(&[(14.0, 6.0), (18.0, 10.0)]),
            ],
            Icon::Trash => vec![
                line(&[(3.0, 6.0), (21.0, 6.0)]),
                line(&[(5.0, 6.0), (6.0, 22.0), (18.0, 22.0), (19.0, 6.0)]),
                line(&[(8.0, 6.0), (8.0, 2.0), (16.0, 2.0), (16.0, 6.0)]),
                line(&[(10.0, 11.0), (10.0, 17.0)]),
                line(&[(14.0, 11.0), (14.0, 17.0)]),
            ],
            Icon::ChevronUp => vec![line(&[(6.0, 15.0), (12.0, 9.0), (18.0, 15.0)])],
            Icon::ChevronDown => vec![line(&[(6.0, 9.0), (12.0, 15.0), (18.0, 9.0)])],
            Icon::ChevronLeft => vec![line(&[(15.0, 6.0), (9.0, 12.0), (15.0, 18.0)])],
            Icon::ChevronRight => vec![line(&[(9.0, 6.0), (15.0, 12.0), (9.0, 18.0)])],
            Icon::Funnel => vec![Path {
                points: [
                    (3.0, 4.0),
                    (21.0, 4.0),
                    (14.0, 12.5),
                    (14.0, 20.0),
                    (10.0, 18.0),
                    (10.0, 12.5),
                ]
                .map(|(x, y)| pos2(x, y))
                .to_vec(),
                closed: true,
            }],
            Icon::Activity => vec![line(&[
                (2.0, 12.0),
                (6.0, 12.0),
                (9.0, 3.0),
                (15.0, 21.0),
                (18.0, 12.0),
                (22.0, 12.0),
            ])],
            Icon::Undo => {
                let mut sweep = vec![pos2(4.0, 9.0), pos2(14.5, 9.0)];
                arc(&mut sweep, 14.5, 14.5, 5.5, -90.0, 90.0);
                sweep.push(pos2(11.0, 20.0));
                vec![
                    line(&[(9.0, 14.0), (4.0, 9.0), (9.0, 4.0)]),
                    Path {
                        points: sweep,
                        closed: false,
                    },
                ]
            }
            Icon::Keyboard => vec![
                rounded_rect(2.0, 5.0, 20.0, 14.0, 2.0),
                line(&[(6.0, 9.0), (18.0, 9.0)]),
                line(&[(8.0, 15.0), (16.0, 15.0)]),
            ],
            Icon::Menu => vec![
                line(&[(4.0, 6.0), (20.0, 6.0)]),
                line(&[(4.0, 12.0), (20.0, 12.0)]),
                line(&[(4.0, 18.0), (20.0, 18.0)]),
            ],
            Icon::Timer => vec![
                line(&[(10.0, 2.0), (14.0, 2.0)]),
                line(&[(12.0, 14.0), (15.0, 11.0)]),
                circle(12.0, 14.0, 8.0),
            ],
        }
    }

    /// Stroke width in pixels at `size` (Lucide's 2 on a 24 grid).
    pub(crate) fn stroke_width(size: f32) -> f32 {
        (2.0 * size / 24.0).max(1.25)
    }
}

/// Paint `icon` centred in `rect` (as large as fits) with `colour`.
pub(crate) fn paint(painter: &Painter, icon: Icon, rect: Rect, colour: Color32) {
    let size = rect.width().min(rect.height());
    let scale = size / 24.0;
    let origin = rect.center() - egui::vec2(12.0, 12.0) * scale;
    let stroke = Stroke::new(Icon::stroke_width(size), colour);
    for path in icon.paths() {
        let points: Vec<Pos2> = path
            .points
            .iter()
            .map(|p| origin + p.to_vec2() * scale)
            .collect();
        painter.add(if path.closed {
            Shape::closed_line(points, stroke)
        } else {
            Shape::line(points, stroke)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_stays_inside_the_lucide_grid() {
        for icon in [
            Icon::CircleDot,
            Icon::Play,
            Icon::Pause,
            Icon::LogIn,
            Icon::LogOut,
            Icon::Repeat,
            Icon::Lock,
            Icon::Timer,
            Icon::Headphones,
            Icon::Settings,
            Icon::Plus,
            Icon::X,
            Icon::Search,
            Icon::Folder,
            Icon::FileAudio,
            Icon::ListMusic,
            Icon::ListPlus,
            Icon::Pencil,
            Icon::Trash,
            Icon::ChevronUp,
            Icon::ChevronDown,
            Icon::ChevronLeft,
            Icon::ChevronRight,
            Icon::Funnel,
            Icon::Activity,
            Icon::Undo,
            Icon::Menu,
            Icon::Keyboard,
        ] {
            let paths = icon.paths();
            assert!(!paths.is_empty(), "{icon:?}");
            for path in paths {
                assert!(path.points.len() >= 2, "{icon:?}");
                for p in path.points {
                    assert!(
                        (0.0..=24.0).contains(&p.x) && (0.0..=24.0).contains(&p.y),
                        "{icon:?} point {p:?} outside the 24 x 24 grid"
                    );
                }
            }
        }
    }
}
