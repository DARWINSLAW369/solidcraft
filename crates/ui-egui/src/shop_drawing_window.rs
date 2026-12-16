//! File > Shop Drawing: a window that shows the sheet before it is saved. Pick two or four views
//! and the paper, fill in the title block, and the preview redraws; Save asks where to write the
//! SVG. The sheet itself is the `file.shop_drawing` command's; this window only draws what it
//! returns (its own small SVG: lines, rectangles and text).
use crate::SolveApp;
use crate::ui_kit;
use egui::{Color32, Pos2, Rect, Stroke, pos2, vec2};
use serde_json::{Value, json};

/// The title block's fields, in the order the window lists them: (parameter, label).
const FIELDS: [(&str, &str); 11] = [
    ("title", "Title"),
    ("part_number", "Part number"),
    ("material", "Material"),
    ("quantity", "Quantity"),
    ("finish", "Finish"),
    ("company", "Company"),
    ("drawn_by", "Drawn by"),
    ("date", "Date"),
    ("revision", "Revision"),
    ("tolerance", "Tolerance"),
    ("notes", "Notes"),
];
const PAPERS: [(&str, &str); 4] = [("letter", "Letter"), ("tabloid", "Tabloid"), ("a4", "A4"), ("a3", "A3")];

/// The open window's choices and the sheet they last made.
#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub four: bool,
    pub paper: String,
    pub fields: Vec<String>,
    /// The parameters `sheet` was made from, so the preview is only remade when they change.
    made_from: Option<Value>,
    sheet: Result<Sheet, String>,
}

impl Default for Sheet {
    fn default() -> Self {
        Sheet { width: 279.4, height: 215.9, marks: Vec::new() }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Sheet {
    width: f32,
    height: f32,
    marks: Vec<Mark>,
}

#[derive(Clone, Debug, PartialEq)]
enum Mark {
    Line { a: Pos2, b: Pos2, width: f32, dashed: bool },
    Rect { rect: Rect, width: f32 },
    Text { at: Pos2, size: f32, text: String, centred: bool, upright: bool, grey: bool },
}

/// Open the window with the design's name as the title.
pub fn open(app: &mut SolveApp) {
    let mut fields = vec![String::new(); FIELDS.len()];
    if let Some(title) = fields.first_mut() {
        title.clone_from(&app.session.doc.name);
    }
    if let Some(quantity) = fields.get_mut(3) {
        *quantity = "1".into();
    }
    // Today's date, which the user can change.
    if let Some(date) = fields.get_mut(7) {
        *date = today();
    }
    app.toolbar_custom.shop_drawing = Some(Form { four: true, paper: "letter".into(), fields, made_from: None, sheet: Err(String::new()) });
}

fn params(form: &Form) -> Value {
    let mut p = json!({"views": if form.four { 4 } else { 2 }, "paper": form.paper});
    for ((key, _), value) in FIELDS.iter().zip(&form.fields) {
        if !value.trim().is_empty() {
            p[*key] = json!(value.trim());
        }
    }
    p
}

/// Draw the window when it is open.
pub fn window(app: &mut SolveApp, ctx: &egui::Context) {
    let Some(mut form) = app.toolbar_custom.shop_drawing.take() else { return };
    let wanted = params(&form);
    if form.made_from.as_ref() != Some(&wanted) {
        form.sheet = app
            .session
            .execute("file.shop_drawing", &wanted)
            .map_err(|e| e.to_string())
            .map(|r| r.get("svg").and_then(Value::as_str).map(read_svg).unwrap_or_default());
        form.made_from = Some(wanted.clone());
    }
    let t = solidcraft_theme::Tokens::get();
    let mut save = false;
    let (closed, action) = ui_kit::Window::new(egui::Id::unique("sc_shop_drawing"), "export", app.tr_label("Shop Drawing"))
        .cards(2.2)
        .actions("Save…", "Close", None)
        .show(ctx, true, |ui| {
            ui.horizontal(|ui| {
                ui.label("Views");
                ui.radio_value(&mut form.four, false, "2 (front, top)");
                ui.radio_value(&mut form.four, true, "4 (+ right, iso)");
                ui.add_space(t.space_12);
                ui.label("Paper");
                for (id, label) in PAPERS {
                    if ui.radio(form.paper == id, label).clicked() {
                        form.paper = id.into();
                    }
                }
            });
            ui.add_space(t.space_8);
            ui.columns(2, |cols| {
                let (left, right) = cols.split_at_mut(1);
                for (i, ((_, label), value)) in FIELDS.iter().zip(form.fields.iter_mut()).enumerate() {
                    let Some(col) = (if i < 6 { left.first_mut() } else { right.first_mut() }) else { continue };
                    col.horizontal(|ui| {
                        ui.add_sized(vec2(90.0, 18.0), egui::Label::new(*label));
                        ui.add(egui::TextEdit::singleline(value).desired_width(f32::INFINITY).char_limit(200));
                    });
                }
            });
            ui.add_space(t.space_8);
            match &form.sheet {
                Ok(sheet) => preview(ui, sheet, t.form_dim),
                Err(e) if !e.is_empty() => {
                    ui.colored_label(t.error, e);
                }
                Err(_) => {}
            }
        });
    if action == ui_kit::Action::Ok {
        save = true;
    }
    let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if closed || esc || action == ui_kit::Action::Cancel {
        return;
    }
    if save && form.sheet.is_ok() {
        let p = params(&form);
        let name = format!("{}-drawing.svg", crate::export_name::offered(app, None, &app.session.doc.name));
        app.pick_save(&name, &["svg"], move |app, path| {
            let Some(path) = path else { return };
            let mut p = p.clone();
            p["path"] = json!(path);
            if app.run("file.shop_drawing", p).is_ok() {
                app.set_status(format!("Shop drawing saved: {path}"), false);
            }
        });
        return;
    }
    app.toolbar_custom.shop_drawing = Some(form);
}

/// The sheet on white paper, as big as the window allows.
fn preview(ui: &mut egui::Ui, sheet: &Sheet, edge: Color32) {
    // Small enough that the title-block fields above it stay in view without scrolling.
    let fit = ui.ctx().content_rect().height() * 0.42 * sheet.width / sheet.height.max(1.0);
    let width = ui.available_width().min(fit).max(200.0);
    let k = width / sheet.width.max(1.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, sheet.height * k), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    // Paper is white whatever the theme: this is the sheet as it prints.
    painter.rect_filled(rect, 0.0, Color32::WHITE);
    painter.rect_stroke(rect, 0.0, Stroke::new(1.0, edge), egui::StrokeKind::Outside);
    let at = |p: Pos2| pos2(rect.left() + p.x * k, rect.top() + p.y * k);
    let ink = Color32::BLACK;
    for mark in &sheet.marks {
        match mark {
            Mark::Line { a, b, width, dashed } => {
                let stroke = Stroke::new((width * k).max(0.6), ink);
                if *dashed {
                    painter.extend(egui::Shape::dashed_line(&[at(*a), at(*b)], stroke, 1.5 * k, 1.0 * k));
                } else {
                    painter.line_segment([at(*a), at(*b)], stroke);
                }
            }
            Mark::Rect { rect: r, width } => {
                painter.rect_stroke(Rect::from_min_max(at(r.min), at(r.max)), 0.0, Stroke::new((width * k).max(0.6), ink), egui::StrokeKind::Middle);
            }
            Mark::Text { at: p, size, text, centred, upright, grey } => {
                let colour = if *grey { Color32::from_gray(90) } else { ink };
                let font = egui::FontId::proportional((size * k).max(6.0));
                let galley = painter.layout_no_wrap(text.clone(), font, colour);
                let mut pos = at(*p);
                if *upright {
                    // Turned a quarter left, as the SVG's rotate(-90).
                    let shape = egui::epaint::TextShape::new(pos2(pos.x - galley.size().y, pos.y + galley.size().x / 2.0), galley, colour)
                        .with_angle(-std::f32::consts::FRAC_PI_2);
                    painter.add(shape);
                    continue;
                }
                if *centred {
                    pos.x -= galley.size().x / 2.0;
                }
                pos.y -= galley.size().y * 0.8;
                painter.galley(pos, galley, colour);
            }
        }
    }
}

/// Read the drawing command's SVG back into marks. Only what that command writes is understood;
/// anything else is skipped.
fn read_svg(svg: &str) -> Sheet {
    let mut sheet = Sheet::default();
    if let (Some(w), Some(h)) = (attr(svg, "width").and_then(mm), attr(svg, "height").and_then(mm)) {
        sheet.width = w;
        sheet.height = h;
    }
    let mut rest = svg;
    let mut first_rect = true;
    while let Some(start) = rest.find('<') {
        rest = &rest[start + 1..];
        let end = rest.find('>').unwrap_or(rest.len());
        let tag = &rest[..end];
        let num = |name: &str| attr(tag, name).and_then(|v| v.parse::<f32>().ok());
        if tag.starts_with("line ") {
            if let (Some(x1), Some(y1), Some(x2), Some(y2)) = (num("x1"), num("y1"), num("x2"), num("y2")) {
                let width = num("stroke-width").unwrap_or(0.25);
                sheet.marks.push(Mark::Line { a: pos2(x1, y1), b: pos2(x2, y2), width, dashed: tag.contains("stroke-dasharray") });
            }
        } else if tag.starts_with("rect ") {
            // The first rectangle is the white paper itself.
            if first_rect {
                first_rect = false;
            } else if let (Some(x), Some(y), Some(w), Some(h)) = (num("x"), num("y"), num("width"), num("height")) {
                sheet.marks.push(Mark::Rect { rect: Rect::from_min_size(pos2(x, y), vec2(w, h)), width: num("stroke-width").unwrap_or(0.35) });
            }
        } else if tag.starts_with("text ") {
            let after = &rest[end.saturating_add(1).min(rest.len())..];
            let text = after.split('<').next().unwrap_or("");
            if let (Some(x), Some(y)) = (num("x"), num("y")) {
                sheet.marks.push(Mark::Text {
                    at: pos2(x, y),
                    size: num("font-size").unwrap_or(3.0),
                    text: unescape(text),
                    centred: tag.contains("text-anchor=\"middle\""),
                    upright: tag.contains("rotate(-90"),
                    grey: tag.contains("fill=\"#"),
                });
            }
        }
        rest = &rest[end.min(rest.len())..];
    }
    sheet
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let start = tag.find(&key)? + key.len();
    let len = tag[start..].find('"')?;
    tag.get(start..start + len)
}

fn mm(v: &str) -> Option<f32> {
    v.trim_end_matches("mm").parse().ok()
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// Today as YYYY-MM-DD (UTC), from the clock; empty when the clock cannot be read.
fn today() -> String {
    let Ok(d) = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH) else { return String::new() };
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let z = (d.as_secs() / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preview_reads_the_drawing_commands_svg() {
        let mut s = solidcraft_engine::Session::default();
        s.execute("solid.box", &json!({"length": 100, "width": 60, "height": 20, "body_name": "Plate"})).unwrap();
        let r = s.execute("file.shop_drawing", &json!({"title": "Plate"})).unwrap();
        let sheet = read_svg(r["svg"].as_str().unwrap());
        assert!(sheet.width > 200.0 && sheet.height > 150.0);
        assert!(sheet.marks.iter().filter(|m| matches!(m, Mark::Line { .. })).count() > 12);
        assert!(sheet.marks.iter().any(|m| matches!(m, Mark::Text { text, .. } if text == "Plate")));
        assert!(sheet.marks.iter().any(|m| matches!(m, Mark::Text { text, .. } if text == "FRONT")));
    }
}
