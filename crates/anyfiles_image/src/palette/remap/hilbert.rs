// Port of image-q 4.0.0 src/image/nearestColor.ts, src/image/array.ts,
// src/image/riemersma.ts, src/image/spaceFillingCurves/hilbertCurve.ts, and
// `Palette.getNearestColor` of src/utils/palette.ts (MIT, Copyright
// 2015-2018 Igor Bezkrovnyi).

//! Space-filling Hilbert curve traversal for Riemersma dithering.

use crate::palette::fdlibm;

/// A direction of the Hilbert curve of image-q.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Direction {
    Up,
    Left,
    Right,
    Down,
}

/// A step of `walkHilbert`: a walk of the next lower level, or a visit and
/// a move.
#[derive(Clone, Copy)]
pub(super) enum Step {
    Walk(Direction),
    Visit(Direction),
}

impl Direction {
    const ALL: [Self; 4] = [Self::Up, Self::Left, Self::Right, Self::Down];

    const fn index(self) -> usize {
        match self {
            Self::Up => 0,
            Self::Left => 1,
            Self::Right => 2,
            Self::Down => 3,
        }
    }

    pub(super) const fn delta(self) -> (i64, i64) {
        match self {
            Self::Up => (0, -1),
            Self::Left => (-1, 0),
            Self::Right => (1, 0),
            Self::Down => (0, 1),
        }
    }

    /// The steps of `walkHilbert` in this direction.
    pub(super) const fn steps(self) -> [Step; 7] {
        use Direction::{Down, Left, Right, Up};
        use Step::{Visit, Walk};
        match self {
            Left => [
                Walk(Up),
                Visit(Right),
                Walk(Left),
                Visit(Down),
                Walk(Left),
                Visit(Left),
                Walk(Down),
            ],
            Right => [
                Walk(Down),
                Visit(Left),
                Walk(Right),
                Visit(Up),
                Walk(Right),
                Visit(Right),
                Walk(Up),
            ],
            Up => [
                Walk(Left),
                Visit(Down),
                Walk(Up),
                Visit(Right),
                Walk(Up),
                Visit(Up),
                Walk(Right),
            ],
            Down => [
                Walk(Right),
                Visit(Up),
                Walk(Down),
                Visit(Left),
                Walk(Down),
                Visit(Down),
                Walk(Left),
            ],
        }
    }
}

/// The positions that a walk visits, relative to its start: the move from
/// the start to the end, and the bounding box of the visits.
#[derive(Clone, Copy)]
struct WalkSummary {
    end: (i64, i64),
    /// `(min_x, min_y, max_x, max_y)`, or `None` without visits.
    bounds: Option<(i64, i64, i64, i64)>,
}

/// image-q `hilbertCurve`: calls `visit(x, y)` for each pixel in the order
/// of the curve. A walk whose visits are all outside the image is skipped:
/// image-q walks it, but visits no pixel in it.
pub(super) fn hilbert_curve(width: usize, height: usize, mut visit: impl FnMut(usize, usize)) {
    if width == 0 || height == 0 {
        return;
    }
    // `Math.floor(Math.log(maxBound) / Math.log(2) + 1)`, at most 33.
    let max_bound = width.max(height) as f64;
    let level = (fdlibm::log(max_bound) / fdlibm::log(2.0) + 1.0).floor();
    let level = if level >= 1.0 { level as usize } else { 0 };
    // `summaries[l][d]` is the summary of a walk of level `l` in direction
    // `d`.
    let mut summaries = vec![
        [WalkSummary {
            end: (0, 0),
            bounds: None,
        }; 4];
        level + 1
    ];
    for l in 1..=level {
        for direction in Direction::ALL {
            let mut position = (0i64, 0i64);
            let mut bounds: Option<(i64, i64, i64, i64)> = None;
            let mut include = |b: (i64, i64, i64, i64)| {
                bounds = Some(match bounds {
                    None => b,
                    Some(a) => (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)),
                });
            };
            for step in direction.steps() {
                match step {
                    Step::Walk(child) => {
                        let summary = summaries[l - 1][child.index()];
                        if let Some(b) = summary.bounds {
                            include((
                                position.0 + b.0,
                                position.1 + b.1,
                                position.0 + b.2,
                                position.1 + b.3,
                            ));
                        }
                        position.0 += summary.end.0;
                        position.1 += summary.end.1;
                    }
                    Step::Visit(movement) => {
                        include((position.0, position.1, position.0, position.1));
                        let (dx, dy) = movement.delta();
                        position.0 += dx;
                        position.1 += dy;
                    }
                }
            }
            summaries[l][direction.index()] = WalkSummary {
                end: position,
                bounds,
            };
        }
    }
    let mut walker = Walker {
        x: 0,
        y: 0,
        width: width as i64,
        height: height as i64,
        summaries: &summaries,
        visit: &mut visit,
    };
    walker.walk(level, Direction::Up);
    walker.visit_and_move(None);
}

/// The state of `walkHilbert`.
struct Walker<'a, F> {
    x: i64,
    y: i64,
    width: i64,
    height: i64,
    summaries: &'a [[WalkSummary; 4]],
    visit: &'a mut F,
}

impl<F: FnMut(usize, usize)> Walker<'_, F> {
    /// `walkHilbert` with `data.level` equal to `level`.
    fn walk(&mut self, level: usize, direction: Direction) {
        if level < 1 {
            return;
        }
        for step in direction.steps() {
            match step {
                Step::Walk(child) => {
                    let summary = self.summaries[level - 1][child.index()];
                    let inside = summary.bounds.is_some_and(|b| {
                        self.x + b.0 < self.width
                            && self.x + b.2 >= 0
                            && self.y + b.1 < self.height
                            && self.y + b.3 >= 0
                    });
                    if inside {
                        self.walk(level - 1, child);
                    } else {
                        self.x += summary.end.0;
                        self.y += summary.end.1;
                    }
                }
                Step::Visit(movement) => self.visit_and_move(Some(movement)),
            }
        }
    }

    /// image-q `visit`: visits the position when it is in the image, then
    /// moves.
    fn visit_and_move(&mut self, movement: Option<Direction>) {
        if (0..self.width).contains(&self.x) && (0..self.height).contains(&self.y) {
            (self.visit)(self.x as usize, self.y as usize);
        }
        if let Some(movement) = movement {
            let (dx, dy) = movement.delta();
            self.x += dx;
            self.y += dy;
        }
    }
}
