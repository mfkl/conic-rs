use icons::{ALL, Command, Point, parse, without_arcs};

fn p(x: f32, y: f32) -> Point {
    Point { x, y }
}

#[test]
fn every_icon_parses_and_stays_on_its_grid() {
    assert_eq!(ALL.len(), 82);
    for icon in ALL {
        assert!(!icon.layers.is_empty(), "{}", icon.name);
        for layer in icon.layers {
            let commands = parse(layer.data).unwrap_or_else(|e| panic!("{}: {e:?}", icon.name));
            assert!(
                matches!(commands.first(), Some(Command::MoveTo { .. })),
                "{} starts with a move",
                icon.name
            );
            assert!(layer.fill || layer.stroke > 0.0, "{} draws", icon.name);
            for c in commands {
                let to = match c {
                    Command::MoveTo { to }
                    | Command::LineTo { to }
                    | Command::CubicTo { to, .. }
                    | Command::ArcTo { to, .. } => to,
                    Command::Close => continue,
                };
                assert!(
                    (0.0..=24.0).contains(&to.x) && (0.0..=24.0).contains(&to.y),
                    "{} leaves the grid at {to:?}",
                    icon.name
                );
            }
        }
    }
}

#[test]
fn names_are_unique() {
    let mut names: Vec<_> = ALL.iter().map(|i| i.name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), ALL.len());
}

#[test]
fn relative_and_shorthand_commands_become_absolute() {
    assert_eq!(
        parse("m1 2 3 4h5v-1zL0,0").unwrap(),
        [
            Command::MoveTo { to: p(1.0, 2.0) },
            Command::LineTo { to: p(4.0, 6.0) },
            Command::LineTo { to: p(9.0, 6.0) },
            Command::LineTo { to: p(9.0, 5.0) },
            Command::Close,
            Command::LineTo { to: p(0.0, 0.0) },
        ]
    );
}

#[test]
fn arcs_and_curves_keep_their_parameters() {
    assert_eq!(
        parse("M14,6 A2,2 0 1 1 10,6 C1 2 3 4 5 6").unwrap(),
        [
            Command::MoveTo { to: p(14.0, 6.0) },
            Command::ArcTo {
                radius: p(2.0, 2.0),
                rotation: 0.0,
                large_arc: true,
                sweep: true,
                to: p(10.0, 6.0),
            },
            Command::CubicTo {
                c1: p(1.0, 2.0),
                c2: p(3.0, 4.0),
                to: p(5.0, 6.0),
            },
        ]
    );
}

#[test]
fn numbers_split_on_a_second_dot_and_a_sign() {
    assert_eq!(
        parse("M1.5.5L-1-2").unwrap(),
        [
            Command::MoveTo { to: p(1.5, 0.5) },
            Command::LineTo { to: p(-1.0, -2.0) },
        ]
    );
}

#[test]
fn bad_data_is_an_error() {
    assert!(parse("M1").is_err());
    assert!(parse("Q1 2 3 4").is_err());
    assert!(parse("M0 0 A1 1 0 2 0 3 3").is_err());
    assert!(parse("M0 0Z 1 2").is_err());
}

fn ends(commands: &[Command]) -> Vec<Point> {
    commands
        .iter()
        .filter_map(|c| match *c {
            Command::MoveTo { to } | Command::LineTo { to } | Command::CubicTo { to, .. } => {
                Some(to)
            }
            Command::ArcTo { to, .. } => Some(to),
            Command::Close => None,
        })
        .collect()
}

fn close(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() < 1e-3 && (a.y - b.y).abs() < 1e-3
}

#[test]
fn a_half_circle_becomes_two_quarters_on_the_circle() {
    let curves = without_arcs(&parse("M10 6 A2 2 0 0 1 14 6").unwrap());
    assert_eq!(curves.len(), 3);
    let points = ends(&curves);
    assert!(close(points[1], p(12.0, 4.0)), "{:?}", points[1]);
    assert!(close(points[2], p(14.0, 6.0)), "{:?}", points[2]);
    // The control arms of a quarter circle: 0.5523 of the radius.
    let Command::CubicTo { c1, c2, .. } = curves[1] else {
        panic!("{:?}", curves[1])
    };
    assert!(close(c1, p(10.0, 6.0 - 2.0 * 0.552_284_8)), "{c1:?}");
    assert!(close(c2, p(12.0 - 2.0 * 0.552_284_8, 4.0)), "{c2:?}");
}

#[test]
fn every_icon_without_arcs_has_only_lines_and_curves_on_its_grid() {
    for icon in ALL {
        for layer in icon.layers {
            let commands = layer.commands();
            let curves = layer.curves();
            assert!(
                !curves.iter().any(|c| matches!(c, Command::ArcTo { .. })),
                "{}",
                icon.name
            );
            let (before, after) = (ends(&commands), ends(&curves));
            for end in &before {
                assert!(
                    after.iter().any(|a| close(*a, *end)),
                    "{} lost {end:?}",
                    icon.name
                );
            }
            for c in curves {
                if let Command::CubicTo { c1, c2, to } = c {
                    for q in [c1, c2, to] {
                        assert!(
                            (-0.5..=24.5).contains(&q.x) && (-0.5..=24.5).contains(&q.y),
                            "{} leaves the grid at {q:?}",
                            icon.name
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn arcs_with_a_zero_radius_are_lines_and_radii_too_small_grow() {
    assert_eq!(
        without_arcs(&parse("M0 0 A0 3 0 0 1 4 0").unwrap()),
        [
            Command::MoveTo { to: p(0.0, 0.0) },
            Command::LineTo { to: p(4.0, 0.0) },
        ]
    );
    // Radius 1 cannot span 4: it grows to 2, a half circle through (2, -2).
    let points = ends(&without_arcs(&parse("M0 0 A1 1 0 0 1 4 0").unwrap()));
    assert!(points.iter().any(|q| close(*q, p(2.0, -2.0))), "{points:?}");
}
