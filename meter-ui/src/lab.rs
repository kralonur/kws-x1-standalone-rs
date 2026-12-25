//! Session and event pages. All display strings fit the 240 px panel.
use super::*;
use firmware_core::lab::{Controls, Kind, NAMES, Panel, Session};
fn seconds(ms: u64) -> Label {
    Label::starting(b"").fixed_u64(ms / 1000, 0).push(b"s")
}
fn option(v: bool) -> Label {
    Label::starting(if v { b"YES" } else { b"NO" })
}
fn units(n: u16, unit: &[u8]) -> Label {
    if n == 0 {
        Label::starting(b"OFF")
    } else {
        Label::number(n.into(), 0).push(unit)
    }
}
pub fn draw<D: Target>(
    target: &mut D,
    header: &Header<'_>,
    s: &Session,
    c: Controls,
    available: bool,
) {
    draw_header(target, header);
    let cfg = c.config;
    let unit = |v: u64| Label::starting(b"").fixed_u64(v / 3600, 3).push(b"mWh");
    let help;
    let rows = match c.panel {
        Panel::Dips => return,
        Panel::Session => {
            help = "< > pages  hold OK clear";
            let state = if cfg.end == 0 {
                Label::starting(b"OFF")
            } else if s.done {
                Label::starting(b"DONE?")
            } else if s.low != 0 {
                seconds(s.low)
                    .push(b"/")
                    .fixed(cfg.delay.into(), 0)
                    .push(b"s")
            } else if s.armed {
                Label::starting(b"ARMED")
            } else {
                Label::starting(b"WAIT")
            };
            let fraction = match (s.above * 1000).checked_div(s.compared) {
                Some(v) => Label::number(v as u32, 1).push(b"%"),
                None => Label::starting(b"--"),
            };
            [
                ("SESSION", state),
                ("Average", Label::number(s.avg_mw(), 3).push(b"W")),
                ("Active", seconds(s.active)),
                ("Idle", seconds(s.measured - s.active)),
                (
                    "Above",
                    units(cfg.watts, b"W ").push(fraction.as_str().as_bytes()),
                ),
            ]
        }
        Panel::Energy => {
            help = "< > pages  hold OK clear";
            let bucket = |i: usize| {
                if i as u32 > s.interval_no {
                    Label::starting(b"--")
                } else {
                    unit(s.interval[i])
                }
            };
            [
                ("ENERGY", unit(s.total)),
                ("This min", bucket(0)),
                ("Prev min", bucket(1)),
                ("2 min ago", bucket(2)),
                ("3 min ago", bucket(3)),
            ]
        }
        Panel::Events => {
            help = if c.edit == 0 {
                "< > pages  OK select"
            } else if available {
                "< > pick  OK graph"
            } else {
                "< > pick  BACK exit"
            };
            let at = s.position(c.event).unwrap_or_default();
            let Some(e) = s.event(at) else {
                text(
                    target,
                    &BOLD,
                    "NO EVENTS",
                    Point::new(LEFT, 60),
                    HorizontalAlignment::Left,
                    YELLOW,
                );
                hint(target, header, "< > pages  BACK exit");
                return;
            };
            let name = match e.kind {
                Kind::Dip => b"DIP" as &[u8],
                Kind::Peak => b"PEAK",
                Kind::Voltage => b"V CHANGE",
                Kind::Done => b"DONE?",
                Kind::Resume => b"RESUME",
            };
            // DONE? and RESUME have no earlier reading to compare with.
            let reading = match e.kind {
                Kind::Done | Kind::Resume => Label::new(),
                _ => Label::number(e.before.into(), 3).push(b" > "),
            }
            .fixed(e.value.into(), 3)
            .push(match e.kind {
                Kind::Voltage | Kind::Dip => b"V",
                _ => b"A",
            });
            [
                (
                    "EVENTS",
                    Label::number(u32::from(at) + 1, 0)
                        .push(b"/")
                        .fixed(s.count.into(), 0),
                ),
                ("Type", Label::starting(name)),
                ("Uptime", Label::starting(b"").fixed_u64(e.ms, 3).push(b"s")),
                ("Reading", reading),
                (
                    "Graph",
                    Label::starting(if available { b"AUTO" } else { b"EXPIRED" }),
                ),
            ]
        }
        Panel::Settings => {
            help = if c.edit == 0 {
                "< > pages  OK edit"
            } else {
                "< > set  OK next  BACK"
            };
            [
                (NAMES[0], units(cfg.end, b"mA")),
                (NAMES[1], units(cfg.delay, b"s")),
                (NAMES[2], option(cfg.pause)),
                (NAMES[3], units(cfg.watts, b"W")),
                (NAMES[4], units(cfg.dim, b"s")),
            ]
        }
    };
    for (i, (name, v)) in rows.into_iter().enumerate() {
        let y = 35 + 20 * i as i32;
        let active = if c.panel == Panel::Settings {
            c.edit == i as u8 + 1
        } else {
            i == 0
        };
        text(
            target,
            &BOLD,
            name,
            Point::new(LEFT, y),
            HorizontalAlignment::Left,
            if active { YELLOW } else { MUTED },
        );
        text(
            target,
            fit_text(v.len, 120),
            v.as_str(),
            Point::new(RIGHT, y),
            HorizontalAlignment::Right,
            if active { YELLOW } else { WHITE },
        );
    }
    hint(target, header, help);
}
pub fn alert<D: Target>(target: &mut D, pause: bool) {
    target
        .fill_solid(
            &Rectangle::new(Point::new(0, 119), Size::new(240, 16)),
            Rgb565::BLACK,
        )
        .ok();
    text(
        target,
        &BOLD,
        if pause {
            "CHARGE DONE?  PAUSED"
        } else {
            "CHARGE COMPLETE?"
        },
        Point::new(LEFT, 132),
        HorizontalAlignment::Left,
        YELLOW,
    );
}
