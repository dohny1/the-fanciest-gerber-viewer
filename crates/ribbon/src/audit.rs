//! Records the ribbon as it was really laid out, for the `ribbon-design` checker.

use crate::Cmd;
use eframe::egui::{Context, Id, Rect, Response, Ui, pos2, vec2};

fn push(ctx: &Context, line: String) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<String>>(Id::unique("ribbon audit")).push(line));
}

pub(crate) fn group(ui: &Ui, title: &str) {
    push(ui.ctx(), format!("{{\"group\": {title:?}, \"x\": {:.1}}}", ui.cursor().left()));
}

pub(crate) fn tab(ui: &Ui, text: &str, on: bool, r: Rect) {
    push(ui.ctx(), format!(
        "{{\"tab\": {text:?}, \"on\": {on}, \"rect\": [{:.1}, {:.1}, {:.1}, {:.1}]}}", r.left(), r.top(), r.width(), r.height()
    ));
}

pub(crate) fn page(ui: &Ui, r: Rect) {
    push(ui.ctx(), format!("{{\"page\": [{:.1}, {:.1}, {:.1}, {:.1}]}}", r.left(), r.top(), r.width(), r.height()));
}

pub(crate) fn command(resp: &Response, cmd: &Cmd, size: &str) {
    let r = resp.rect;
    let key = cmd.key.as_ref().map_or("", |k| &k.text);
    push(&resp.ctx, format!(
        "{{\"label\": {:?}, \"tip\": {:?}, \"key\": {key:?}, \"icon\": \"{:?}{}\", \"size\": \"{size}\", \"enabled\": {}, \"bare\": {}, \"rect\": [{:.1}, {:.1}, {:.1}, {:.1}]}}",
        cmd.label, cmd.tip, cmd.icon, if cmd.mark { "+mark" } else { "" }, cmd.enabled, cmd.bare, r.left(), r.top(), r.width(), r.height()
    ));
}

pub(crate) fn keycap(ui: &Ui, text: &str, cap: Rect, button: Rect, size: &str) {
    let icon = Rect::from_center_size(pos2(button.center().x, button.top() + 18.0), vec2(20.0, 20.0));
    let j = |r: Rect| format!("[{:.2}, {:.2}, {:.2}, {:.2}]", r.left(), r.top(), r.width(), r.height());
    // `edge` is the thickness of the cap's outline: left, top, right, bottom.
    push(ui.ctx(), format!(
        "{{\"keycap\": {text:?}, \"size\": \"{size}\", \"rect\": {}, \"button\": {}, \"iconbox\": {}, \"edge\": [1, 1, 1, 1]}}",
        j(cap), j(button), j(icon)
    ));
}

pub(crate) fn title(ui: &Ui, text: &str, at: Rect) {
    push(ui.ctx(), format!("{{\"title\": {text:?}, \"y\": {:.1}}}", at.top()));
}

pub(crate) fn end(ui: &Ui, x: f32) {
    push(ui.ctx(), format!("{{\"end\": {x:.1}}}"));
}

pub(crate) fn field(ui: &Ui, text: &str, label: Rect, input: Rect) {
    let j = |r: Rect| format!("[{:.1}, {:.1}, {:.1}, {:.1}]", r.left(), r.top(), r.width(), r.height());
    push(ui.ctx(), format!("{{\"field\": {text:?}, \"text\": {}, \"input\": {}}}", j(label), j(input)));
}

/// Everything recorded since the last call, as a JSON list in drawing order.
pub fn take(ctx: &Context) -> String {
    let v = ctx.data_mut(|d| std::mem::take(d.get_temp_mut_or_default::<Vec<String>>(Id::unique("ribbon audit"))));
    format!("[\n{}\n]", v.join(",\n"))
}
