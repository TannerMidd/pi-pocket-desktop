//! Where widgets can be, as pure numbers. The same rules as `web/widget-places.js` of the server.

use super::Place;

/// The room that the conversation always keeps. A dock that does not leave it shows its widgets as pills.
pub(crate) const CHAT: (f32, f32) = (420.0, 320.0);
pub(crate) const FLOAT: (f32, f32) = (340.0, 420.0);
pub(crate) const FLOAT_MIN: (f32, f32) = (220.0, 140.0);
/// The distance of a float to the edges of the app.
pub(crate) const EDGE: f32 = 12.0;
/// The room that the app makes for a widget held over a dock.
pub(crate) const PEEK: f32 = 28.0;
const SNAP: f32 = 16.0;
const REACH: f32 = 72.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub(crate) const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub(crate) fn right(&self) -> f32 {
        self.x + self.w
    }
    pub(crate) fn bottom(&self) -> f32 {
        self.y + self.h
    }
    fn has(&self, (x, y): (f32, f32)) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.bottom()
    }
}

/// The room of the app that docks share.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rooms {
    /// Right of the sidebar.
    pub main: Rect,
    /// The session list, while the sidebar is open.
    pub list: Option<Rect>,
    /// The window below its own buttons.
    pub area: Rect,
    /// The width of a panel that is open beside the conversation.
    pub panel: f32,
    pub gap: f32,
    /// The column of the messages and the message box.
    pub chat: Option<Rect>,
}

/// The distance to the nearest 2 edges, so a float keeps its corner when the window changes its size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Anchor {
    pub from_right: bool,
    pub dx: f32,
    pub from_bottom: bool,
    pub dy: f32,
    pub w: f32,
    pub h: f32,
}

fn clamp(n: f32, low: f32, high: f32) -> f32 {
    n.max(low).min(low.max(high))
}

pub(crate) fn anchor(rect: Rect, area: Rect) -> Anchor {
    let (left, right) = (rect.x - area.x, area.right() - rect.right());
    let (top, bottom) = (rect.y - area.y, area.bottom() - rect.bottom());
    Anchor {
        from_right: right < left,
        dx: right.min(left),
        from_bottom: bottom < top,
        dy: bottom.min(top),
        w: rect.w,
        h: rect.h,
    }
}

/// The rectangle of a float: all of it in view, whatever was kept.
pub(crate) fn float_rect(at: Anchor, area: Rect) -> Rect {
    let w = clamp(at.w, FLOAT_MIN.0, area.w - 2.0 * EDGE);
    let h = clamp(at.h, FLOAT_MIN.1, area.h - 2.0 * EDGE);
    let x = if at.from_right { area.right() - at.dx - w } else { area.x + at.dx };
    let y = if at.from_bottom { area.bottom() - at.dy - h } else { area.y + at.dy };
    Rect::new(
        clamp(x, area.x + EDGE, area.right() - EDGE - w).round(),
        clamp(y, area.y + EDGE, area.bottom() - EDGE - h).round(),
        w.round(),
        h.round(),
    )
}

/// Where a float opens that the person never placed: beside the chat's column, or at the bottom right.
pub(crate) fn first_float(rooms: &Rooms) -> Rect {
    let area = rooms.area;
    let beside = rooms.chat.and_then(|chat| {
        let right = area.right() - EDGE - (chat.right() + EDGE);
        let left = chat.x - EDGE - (rooms.main.x + EDGE);
        let (room, at_right) = if right >= FLOAT_MIN.0 {
            (right, true)
        } else if left >= FLOAT_MIN.0 {
            (left, false)
        } else {
            return None;
        };
        let (w, h) = (FLOAT.0.min(room), FLOAT.1.min(area.h - 2.0 * EDGE));
        let x = if at_right { chat.right() + EDGE } else { chat.x - EDGE - w };
        Some(Rect::new(x.round(), (area.bottom() - EDGE - h).round(), w.round(), h))
    });
    beside.unwrap_or_else(|| {
        let at = Anchor { from_right: true, dx: 24.0, from_bottom: true, dy: 88.0, w: FLOAT.0, h: FLOAT.1 };
        float_rect(at, area)
    })
}

/// A float near an edge of the app, or beside the chat's column, goes to 12 from it.
pub(crate) fn snap(rect: Rect, rooms: &Rooms) -> Rect {
    let area = rooms.area;
    let near = |at: f32, line: f32| (at - line).abs() <= SNAP;
    let mut lines = vec![area.x + EDGE, area.right() - EDGE - rect.w];
    if let Some(chat) = rooms.chat {
        lines.extend([chat.right() + EDGE, chat.x - EDGE - rect.w]);
    }
    let (top, bottom) = (area.y + EDGE, area.bottom() - EDGE - rect.h);
    Rect {
        x: lines.into_iter().find(|line| near(rect.x, *line)).unwrap_or(rect.x),
        y: if near(rect.y, top) {
            top
        } else if near(rect.y, bottom) {
            bottom
        } else {
            rect.y
        },
        ..rect
    }
}

/// An edge or a corner of a float: -1, 0 or 1 for each axis.
pub(crate) type Grip = (i8, i8);

/// The rectangle of a float when the person drags a grip by `dx` and `dy`.
pub(crate) fn resize(rect: Rect, (gx, gy): Grip, dx: f32, dy: f32, area: Rect) -> Rect {
    let Rect { mut x, mut y, mut w, mut h } = rect;
    match gx {
        1 => w = clamp(w + dx, FLOAT_MIN.0, area.right() - EDGE - x),
        -1 => {
            let end = x + w;
            w = clamp(w - dx, FLOAT_MIN.0, end - area.x - EDGE);
            x = end - w;
        }
        _ => {}
    }
    match gy {
        1 => h = clamp(h + dy, FLOAT_MIN.1, area.bottom() - EDGE - y),
        -1 => {
            let end = y + h;
            h = clamp(h - dy, FLOAT_MIN.1, end - area.y - EDGE);
            y = end - h;
        }
        _ => {}
    }
    Rect::new(x, y, w, h)
}

pub(crate) const DOCKS: [Place; 4] = [Place::Left, Place::Right, Place::Bottom, Place::Sidebar];

/// The size that the person gave each dock, in the order of [`DOCKS`].
pub(crate) type Sizes = [Option<f32>; 4];

pub(crate) fn dock_index(place: Place) -> Option<usize> {
    DOCKS.iter().position(|d| *d == place)
}

/// The size of a dock (its width, or its height for the bottom and the sidebar), in the room there is for it.
pub(crate) fn dock_size(sizes: &Sizes, dock: Place, rooms: &Rooms) -> f32 {
    let (usual, least, room) = match dock {
        Place::Bottom => (240.0, 140.0, rooms.main.h),
        Place::Sidebar => (220.0, 120.0, rooms.list.map_or(0.0, |l| l.h)),
        _ => (340.0, 260.0, rooms.main.w),
    };
    let kept = dock_index(dock).and_then(|i| sizes.get(i).copied().flatten());
    clamp(kept.unwrap_or(usual), least, (room / 2.0).floor())
}

/// The docks that show now, of those that hold an open widget. The conversation keeps its room, and the right dock
/// stays longest.
pub(crate) fn docks_that_fit(sizes: &Sizes, wanted: [bool; 4], rooms: &Rooms) -> [bool; 4] {
    let [left, right, bottom, sidebar] = wanted;
    let mut width = rooms.main.w - rooms.panel - CHAT.0;
    let mut fits = |wants: bool, dock: Place| {
        let size = dock_size(sizes, dock, rooms) + rooms.gap;
        let ok = wants && size <= width;
        if ok {
            width -= size;
        }
        ok
    };
    let right = fits(right, Place::Right);
    let left = fits(left, Place::Left);
    let bottom = bottom && dock_size(sizes, Place::Bottom, rooms) + rooms.gap <= rooms.main.h - CHAT.1;
    [left, right, bottom, sidebar && rooms.list.is_some()]
}

/// Where each dock is. `side` is the room that the left and the right dock take from the bottom one now.
pub(crate) fn dock_rect(sizes: &Sizes, dock: Place, rooms: &Rooms, side: (f32, f32)) -> Option<Rect> {
    let main = rooms.main;
    let size = dock_size(sizes, dock, rooms);
    Some(match dock {
        Place::Left => Rect { w: size, ..main },
        Place::Right => Rect { x: main.right() - size, w: size, ..main },
        Place::Bottom => {
            Rect::new(main.x + side.0, main.bottom() - size, main.w - side.0 - side.1, size)
        }
        Place::Sidebar => {
            let list = rooms.list?;
            Rect { y: list.bottom() - size, h: size, ..list }
        }
        _ => return None,
    })
}

pub(crate) fn outside(at: (f32, f32), window: Rect) -> bool {
    at.0 < window.x || at.1 < window.y || at.0 >= window.right() || at.1 >= window.bottom()
}

/// The dock under the pointer while the person drags a widget, or `None`: it floats there.
pub(crate) fn dock_at(at: (f32, f32), rooms: &Rooms) -> Option<Place> {
    if rooms.list.is_some_and(|list| list.has(at)) {
        return Some(Place::Sidebar);
    }
    let main = rooms.main;
    [
        (Place::Left, at.0 - main.x),
        (Place::Right, main.right() - at.0),
        (Place::Bottom, main.bottom() - at.1),
    ]
    .into_iter()
    .min_by(|a, b| a.1.total_cmp(&b.1))
    .filter(|(_, far)| *far <= REACH)
    .map(|(dock, _)| dock)
}

/// The time left until `until`, as a pill shows it.
pub(crate) fn time_left(until_ms: f64, now_ms: f64) -> String {
    let seconds = ((until_ms - now_ms) / 1000.0).ceil().max(0.0) as u64;
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{:02}", seconds % 60)
    } else {
        format!("{minutes}:{:02}", seconds % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rooms() -> Rooms {
        Rooms {
            main: Rect::new(400.0, 8.0, 1032.0, 884.0),
            list: Some(Rect::new(72.0, 8.0, 312.0, 884.0)),
            area: Rect::new(0.0, 0.0, 1440.0, 900.0),
            panel: 0.0,
            gap: 6.0,
            chat: Some(Rect::new(480.0, 700.0, 640.0, 150.0)),
        }
    }

    #[test]
    fn a_float_keeps_its_corner_and_stays_in_view() {
        let area = rooms().area;
        let at = anchor(Rect::new(1000.0, 400.0, 340.0, 420.0), area);
        assert!(at.from_right && at.from_bottom);
        let small = float_rect(at, Rect::new(0.0, 0.0, 1000.0, 700.0));
        assert_eq!((small.right(), small.bottom()), (900.0, 620.0));
        let tiny = float_rect(at, Rect::new(0.0, 0.0, 300.0, 200.0));
        assert_eq!(tiny, Rect::new(12.0, 12.0, 276.0, 176.0));
    }

    #[test]
    fn a_float_snaps_to_the_edges_and_to_the_chat() {
        let r = rooms();
        assert_eq!(snap(Rect::new(20.0, 25.0, 300.0, 200.0), &r), Rect::new(12.0, 12.0, 300.0, 200.0));
        assert_eq!(snap(Rect::new(1125.0, 300.0, 250.0, 200.0), &r).x, 1132.0);
        assert_eq!(snap(Rect::new(700.0, 300.0, 250.0, 200.0), &r).x, 700.0);
        assert_eq!(first_float(&r).x, 1132.0);
    }

    #[test]
    fn the_pointer_finds_the_nearest_dock() {
        let r = rooms();
        assert_eq!(dock_at((410.0, 400.0), &r), Some(Place::Left));
        assert_eq!(dock_at((1400.0, 400.0), &r), Some(Place::Right));
        assert_eq!(dock_at((800.0, 850.0), &r), Some(Place::Bottom));
        assert_eq!(dock_at((200.0, 300.0), &r), Some(Place::Sidebar));
        assert_eq!(dock_at((800.0, 400.0), &r), None);
        assert!(outside((1450.0, 20.0), r.area) && !outside((3.0, 3.0), r.area));
    }

    #[test]
    fn the_chat_keeps_its_room_and_the_right_dock_stays_longest() {
        let mut r = rooms();
        let sizes = Sizes::default();
        let all = [true; 4];
        assert_eq!(docks_that_fit(&sizes, all, &r), [false, true, true, true]);
        r.main.w = 1200.0;
        assert_eq!(docks_that_fit(&sizes, all, &r), all);
        r.panel = 460.0;
        r.main.h = 500.0;
        r.list = None;
        assert_eq!(docks_that_fit(&sizes, all, &r), [false; 4]);
        r.panel = 300.0;
        assert_eq!(docks_that_fit(&sizes, all, &r), [false, true, false, false]);
    }

    #[test]
    fn a_dock_has_a_smallest_size_and_at_most_half_the_room() {
        let r = rooms();
        assert_eq!(dock_size(&[Some(40.0); 4], Place::Right, &r), 260.0);
        assert_eq!(dock_size(&[Some(4000.0); 4], Place::Right, &r), 516.0);
        let bottom = dock_rect(&Sizes::default(), Place::Bottom, &r, (0.0, 346.0)).expect("a place");
        assert_eq!(bottom, Rect::new(400.0, 652.0, 686.0, 240.0));
    }

    #[test]
    fn a_grip_keeps_the_other_edge() {
        let area = rooms().area;
        let from = Rect::new(500.0, 300.0, 340.0, 420.0);
        let left = resize(from, (-1, 0), 400.0, 0.0, area);
        assert_eq!((left.w, left.right()), (220.0, 840.0));
        assert_eq!(resize(from, (1, 1), 10.0, 900.0, area), Rect::new(500.0, 300.0, 350.0, 588.0));
    }

    #[test]
    fn the_time_left_is_short() {
        assert_eq!(time_left(61_000.0, 0.0), "1:01");
        assert_eq!(time_left(3_725_000.0, 0.0), "1:02:05");
        assert_eq!(time_left(0.0, 5.0), "0:00");
    }
}
