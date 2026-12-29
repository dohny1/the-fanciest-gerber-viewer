//! Test driver: `FABVIEW_SCRIPT=file` runs one command per line through real input events.
//!
//! `click x y`, `double x y`, `ctrl on` or `ctrl off`, `move x y`, `drag x y x y`, `scroll x y amount`, `type text`,
//! `do ActionName`, `wait` (until idle), `frames n`, `shot file.png`, `report file.html`,
//! `size width height`, `ribbon file.json` (what the last frame drew), `quit`

use crate::app::{Action, App};
use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, pos2, vec2};
use std::collections::VecDeque;

#[derive(Default)]
pub struct Script {
    lines: VecDeque<String>,
    events: VecDeque<Vec<Event>>,
    pause: u32,
}

impl Script {
    pub fn from_env() -> Script {
        let text = std::env::var("FABVIEW_SCRIPT").ok().and_then(|f| std::fs::read_to_string(f).ok());
        let lines = text.unwrap_or_default().lines().map(str::to_string).collect();
        Script { lines, pause: 5, ..Default::default() }
    }

    pub fn feed(&mut self, input: &mut egui::RawInput) {
        if self.lines.is_empty() && self.events.is_empty() {
            return;
        }
        // Ignore the real mouse while the script runs.
        input.events.retain(|e| !matches!(e, Event::PointerMoved(_) | Event::PointerGone | Event::MouseMoved(_)));
        input.events.extend(self.events.pop_front().unwrap_or_default());
    }
}

fn button(at: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

pub fn step(app: &mut App, ctx: &egui::Context) {
    let ribbon = ribbon::audit::take(ctx);
    let busy = app.busy().is_some();
    let s = app.script();
    if s.lines.is_empty() {
        return;
    }
    ctx.request_repaint();
    if !s.events.is_empty() {
        return;
    }
    if s.pause > 0 {
        s.pause -= 1;
        return;
    }
    let Some(line) = s.lines.pop_front() else { return };
    let (word, rest) = line.split_once(' ').unwrap_or((&line, ""));
    let n: Vec<f32> = rest.split(' ').filter_map(|v| v.parse().ok()).collect();
    let at = |i: usize| pos2(n[i], n[i + 1]);
    s.pause = 3;
    match word {
        "wait" if busy => s.lines.push_front(line.clone()),
        "frames" => s.pause = n[0] as u32,
        "move" => s.events.push_back(vec![Event::PointerMoved(at(0))]),
        "click" => {
            s.events.push_back(vec![Event::PointerMoved(at(0))]);
            s.events.push_back(vec![button(at(0), true)]);
            s.events.push_back(vec![button(at(0), false)]);
        }
        "double" => {
            s.events.push_back(vec![Event::PointerMoved(at(0))]);
            for down in [true, false, true, false] {
                s.events.push_back(vec![button(at(0), down)]);
            }
        }
        "ctrl" => {
            let m = if rest == "on" { Modifiers::COMMAND.plus(Modifiers::CTRL) } else { Modifiers::NONE };
            s.events.push_back(vec![Event::ModifiersChanged(m)]);
        }
        "drag" => {
            s.events.push_back(vec![Event::PointerMoved(at(0))]);
            s.events.push_back(vec![button(at(0), true)]);
            for i in 1..=8 {
                s.events.push_back(vec![Event::PointerMoved(at(0).lerp(at(2), i as f32 / 8.0))]);
            }
            s.events.push_back(vec![button(at(2), false)]);
        }
        "scroll" => {
            s.events.push_back(vec![Event::PointerMoved(at(0))]);
            s.events.push_back(vec![Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, n[2]),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: Modifiers::NONE,
            }]);
            s.pause = 12;
        }
        "type" => s.events.push_back(vec![Event::Text(rest.to_string())]),
        "do" => match Action::ALL.iter().find(|a| format!("{a:?}") == rest) {
            Some(a) => app.run(*a, ctx),
            None => eprintln!("unknown action {rest}"),
        },
        "size" => {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(n[0], n[1])));
            s.pause = 15;
        }
        "ribbon" => {
            let text = format!("{{\"width\": {}, \"commands\": {ribbon}}}", ctx.content_rect().width());
            std::fs::write(rest, text).expect("ribbon file");
        }
        "report" => app.export(std::path::Path::new(rest)),
        "shot" => {
            let file = rest.to_string();
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(
                move |image| {
                    let f = std::fs::File::create(&file).expect("screenshot file");
                    let mut e = png::Encoder::new(std::io::BufWriter::new(f), image.width() as u32, image.height() as u32);
                    e.set_color(png::ColorType::Rgba);
                    let bytes: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
                    e.write_header().and_then(|mut w| w.write_image_data(&bytes)).expect("screenshot");
                },
            )));
            s.pause = 6;
        }
        "quit" => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        _ => {}
    }
}
