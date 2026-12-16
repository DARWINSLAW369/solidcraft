//! A shop drawing: one printable sheet with two views (front and top) or four (front, top,
//! right and an iso picture) of the visible bodies, overall sizes on the flat views, and a title
//! block with the usual shop information. The lines are the view DXF's ([`crate::mesh_lines`]):
//! visible edges solid, hidden edges dashed. The sheet is SVG in millimetres, so any browser
//! prints it to paper or PDF at true scale.

use std::fmt::Write as _;

use serde_json::{Value, json};
use solidcore_record::Vec2;
use solidcraft_viewport::{Camera, StandardView};

use super::CommandSpec;
use crate::mesh_lines::{self, Refused, Stage, View};
use crate::params::{bad, num, str_};
use crate::{Result, Session};

const CMD: &str = "file.shop_drawing";

pub static COMMANDS: &[CommandSpec] = &[CommandSpec::new(CMD, "Shop Drawing", crate::checked!("file.shop_drawing", shop_drawing))
    .icon("export")
    .noundo()
    .params("views?: 2|4 (2 = front and top, 4 = front, top, right and iso; default 4); paper?: letter|tabloid|a4|a3 (landscape, default letter); title?, part_number?, material?, quantity?, finish?, company?, drawn_by?, date?, revision?, notes?: text for the title block (each at most 200 characters); tolerance?: text such as \"±0.1 mm unless noted\"; hidden?: dashed|omit (hidden edges, default dashed); path?: .svg file (else returns the svg text). Draws the visible bodies third-angle: top above front, right beside it, iso in the corner, at one scale chosen to fit (shown in the title block); overall width, depth and height are dimensioned on the flat views.")];

/// Paper, landscape, in mm.
fn paper(name: &str) -> Option<(f64, f64)> {
    Some(match name {
        "letter" => (279.4, 215.9),
        "tabloid" => (431.8, 279.4),
        "a4" => (297.0, 210.0),
        "a3" => (420.0, 297.0),
        _ => return None,
    })
}

/// Scales a shop drawing uses: full size, reductions and enlargements.
const SCALES: &[(f64, &str)] = &[
    (10.0, "10:1"),
    (5.0, "5:1"),
    (4.0, "4:1"),
    (2.0, "2:1"),
    (1.0, "1:1"),
    (0.5, "1:2"),
    (0.4, "1:2.5"),
    (0.25, "1:4"),
    (0.2, "1:5"),
    (0.1, "1:10"),
    (0.05, "1:20"),
    (0.02, "1:50"),
    (0.01, "1:100"),
];

struct ViewLines {
    lines: Vec<(Vec2, Vec2, bool)>,
    min: Vec2,
    max: Vec2,
}

impl ViewLines {
    fn size(&self) -> Vec2 {
        Vec2::new(self.max.x - self.min.x, self.max.y - self.min.y)
    }
}

fn project(scene: &mesh_lines::Scene, target: solidcore_record::Vec3, view: StandardView, dashed: bool) -> Result<ViewLines> {
    let mut cam = Camera { target, fov: 0.0, distance: 1000.0, ..Default::default() };
    cam.set_view(view);
    let drawing = mesh_lines::drawing(scene, &[], &View::from_camera(&cam)).map_err(|e| bad(CMD, refused(e)))?;
    let mut min = Vec2::new(f64::INFINITY, f64::INFINITY);
    let mut max = Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
    let mut lines = Vec::new();
    for l in drawing.lines {
        if l.hidden && !dashed {
            continue;
        }
        for p in [l.a, l.b] {
            min = Vec2::new(min.x.min(p.x), min.y.min(p.y));
            max = Vec2::new(max.x.max(p.x), max.y.max(p.y));
        }
        lines.push((l.a, l.b, l.hidden));
    }
    if lines.is_empty() {
        return Err(bad(CMD, "nothing visible to draw"));
    }
    Ok(ViewLines { lines, min, max })
}

/// What a refusal of the sheet's lines says.
fn refused(e: Refused) -> String {
    match e {
        Refused::Cancelled => "shop drawing cancelled".into(),
        Refused::Work | Refused::Memory => format!("{e}: hide bodies, or draw fewer views"),
        Refused::EyePlane | Refused::Invalid(_) => e.to_string(),
    }
}

fn text_param(p: &Value, key: &str) -> Result<String> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::String(s)) if s.chars().count() <= 200 => Ok(s.clone()),
        Some(Value::Number(n)) => Ok(n.to_string()),
        _ => Err(bad(CMD, format!("{key} must be text of at most 200 characters"))),
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn size_text(v: f64) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.to_string()
}

fn shop_drawing(s: &mut Session, p: &Value) -> Result<Value> {
    let four = match num(p, "views") {
        None if p.get("views").is_none() => true,
        Some(4.0) => true,
        Some(2.0) => false,
        _ => return Err(bad(CMD, "views must be 2 or 4")),
    };
    let paper_name = match p.get("paper") {
        None => "letter",
        Some(_) => str_(p, "paper").ok_or_else(|| bad(CMD, "paper must be letter, tabloid, a4 or a3"))?,
    };
    let (pw, ph) = paper(paper_name).ok_or_else(|| bad(CMD, "paper must be letter, tabloid, a4 or a3"))?;
    let dashed = match p.get("hidden") {
        None => true,
        Some(Value::String(v)) if v == "dashed" => true,
        Some(Value::String(v)) if v == "omit" => false,
        _ => return Err(bad(CMD, "hidden must be dashed or omit")),
    };
    let keys = ["title", "part_number", "material", "quantity", "finish", "company", "drawn_by", "date", "revision", "notes", "tolerance"];
    let mut info = std::collections::BTreeMap::new();
    for k in keys {
        info.insert(k, text_param(p, k)?);
    }
    let path = match p.get("path") {
        None => None,
        Some(_) => Some(str_(p, "path").filter(|v| !v.trim().is_empty() && v.len() < 4096).ok_or_else(|| bad(CMD, "invalid path"))?),
    };
    if let Some(path) = path {
        solidcraft_io::vfs::check(path).map_err(|e| crate::EngineError::Other(e.to_string()))?;
    }

    Stage::new("dxf_meshes", 1).check().map_err(|e| bad(CMD, refused(e)))?;
    let scene = mesh_lines::prepare(s, CMD, 0.01, mesh_lines::Ask::default(), |b| s.body_visible(&b.name), refused)?;
    if scene.placements.is_empty() {
        return Err(bad(CMD, "no visible bodies to draw"));
    }
    let target = solidcore_record::Vec3::new(0.0, 0.0, 0.0);
    let front = project(&scene, target, StandardView::Front, dashed)?;
    let top = project(&scene, target, StandardView::Top, dashed)?;
    let right = if four { Some(project(&scene, target, StandardView::Right, dashed)?) } else { None };
    let iso = if four { Some(project(&scene, target, StandardView::Iso, dashed)?) } else { None };

    // Layout: a border 10 mm in, a title block along the bottom right; views in the area above.
    let margin = 10.0;
    let block_h = 42.0;
    let gap = 22.0; // room between views for the size dimensions
    let area_w = pw - 2.0 * margin - 2.0 * gap;
    let area_h = ph - 2.0 * margin - block_h - 2.0 * gap;
    let (fw, fh) = (front.size().x, front.size().y);
    let th = top.size().y;
    let rw = right.as_ref().map_or(0.0, |r| r.size().x);
    let iw = iso.as_ref().map_or(0.0, |r| r.size().x);
    let ih = iso.as_ref().map_or(0.0, |r| r.size().y);
    // Width: front + right (+ iso shares the top row's right column). Height: top + front.
    let need_w = fw + rw.max(iw);
    let need_h = th + fh.max(0.0);
    let need_h = need_h.max(ih + fh);
    let fit = (area_w / need_w.max(1e-9)).min(area_h / need_h.max(1e-9));
    let (scale, scale_name) = SCALES.iter().copied().find(|(k, _)| *k <= fit).unwrap_or((0.01, "1:100"));

    let x0 = margin + gap;
    let y_top_row = margin + gap; // top of the top view (SVG y grows down)
    let front_y = y_top_row + th * scale + gap; // top edge of the front view
    let right_x = x0 + fw * scale + gap;

    let mut svg = String::new();
    let _ = write!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{pw}mm\" height=\"{ph}mm\" viewBox=\"0 0 {pw} {ph}\" font-family=\"Arial, Helvetica, sans-serif\">\n<rect width=\"{pw}\" height=\"{ph}\" fill=\"white\"/>\n<rect x=\"{margin}\" y=\"{margin}\" width=\"{}\" height=\"{}\" fill=\"none\" stroke=\"black\" stroke-width=\"0.5\"/>\n",
        pw - 2.0 * margin,
        ph - 2.0 * margin
    );
    // Each view: place so its min corner (in view coordinates, y up) lands at (left, top).
    let mut place = |v: &ViewLines, left: f64, top: f64| {
        let _ = writeln!(svg, "<g fill=\"none\" stroke=\"black\" stroke-linecap=\"round\">");
        for (a, b, hidden) in &v.lines {
            let map = |q: Vec2| (left + (q.x - v.min.x) * scale, top + (v.max.y - q.y) * scale);
            let (ax, ay) = map(*a);
            let (bx, by) = map(*b);
            if *hidden {
                let _ = writeln!(
                    svg,
                    "<line x1=\"{ax:.3}\" y1=\"{ay:.3}\" x2=\"{bx:.3}\" y2=\"{by:.3}\" stroke-width=\"0.18\" stroke-dasharray=\"1.5 1\"/>"
                );
            } else {
                let _ = writeln!(svg, "<line x1=\"{ax:.3}\" y1=\"{ay:.3}\" x2=\"{bx:.3}\" y2=\"{by:.3}\" stroke-width=\"0.35\"/>");
            }
        }
        let _ = writeln!(svg, "</g>");
    };
    place(&top, x0, y_top_row);
    place(&front, x0, front_y);
    if let Some(r) = &right {
        place(r, right_x, front_y);
    }
    if let Some(i) = &iso {
        place(i, right_x, y_top_row);
    }

    // Overall sizes: width under the front view, height left of the front view, depth left of
    // the top view.
    let mut dims = String::new();
    let mut dim_h = |x1: f64, x2: f64, y: f64, text: String| {
        let _ = writeln!(
            dims,
            "<line x1=\"{x1:.3}\" y1=\"{y:.3}\" x2=\"{x2:.3}\" y2=\"{y:.3}\" stroke=\"black\" stroke-width=\"0.18\" marker-start=\"url(#a)\" marker-end=\"url(#a)\"/><text x=\"{:.3}\" y=\"{:.3}\" font-size=\"3\" text-anchor=\"middle\">{text}</text>",
            (x1 + x2) / 2.0,
            y - 1.2
        );
    };
    let fy_bottom = front_y + fh * scale;
    dim_h(x0, x0 + fw * scale, fy_bottom + 8.0, size_text(fw));
    let mut dim_v = |x: f64, y1: f64, y2: f64, text: String| {
        let my = (y1 + y2) / 2.0;
        let _ = writeln!(
            dims,
            "<line x1=\"{x:.3}\" y1=\"{y1:.3}\" x2=\"{x:.3}\" y2=\"{y2:.3}\" stroke=\"black\" stroke-width=\"0.18\" marker-start=\"url(#a)\" marker-end=\"url(#a)\"/><text x=\"{:.3}\" y=\"{my:.3}\" font-size=\"3\" text-anchor=\"middle\" transform=\"rotate(-90 {:.3} {my:.3})\">{text}</text>",
            x - 1.2,
            x - 1.2
        );
    };
    dim_v(x0 - 8.0, front_y, fy_bottom, size_text(fh));
    dim_v(x0 - 8.0, y_top_row, y_top_row + th * scale, size_text(th));
    let _ = write!(
        svg,
        "<defs><marker id=\"a\" viewBox=\"0 0 6 6\" refX=\"3\" refY=\"3\" markerWidth=\"3\" markerHeight=\"3\" orient=\"auto-start-reverse\"><path d=\"M0,0 L6,3 L0,6 z\"/></marker></defs>\n<g>{dims}</g>\n"
    );
    // Holes: each round wall along Z in the visible bodies, read from the exact faces,
    // sized and placed from the part's lower-left corner in the top view.
    for (x, y, d) in holes_along_z(s) {
        let hx = x0 + (x - top.min.x) * scale;
        let hy = y_top_row + (top.max.y - y) * scale;
        let _ = writeln!(
            svg,
            "<line x1=\"{hx:.3}\" y1=\"{hy:.3}\" x2=\"{:.3}\" y2=\"{:.3}\" stroke=\"black\" stroke-width=\"0.18\"/><text x=\"{:.3}\" y=\"{:.3}\" font-size=\"2.2\">\u{2300}{} ({}, {})</text>",
            hx + 3.0,
            hy - 3.0,
            hx + 3.4,
            hy - 3.4,
            size_text(d),
            size_text(x - top.min.x),
            size_text(y - top.min.y)
        );
    }
    // View names.
    let label = |svg: &mut String, x: f64, y: f64, t: &str| {
        let _ = writeln!(svg, "<text x=\"{x:.3}\" y=\"{y:.3}\" font-size=\"2.8\" fill=\"#444\">{t}</text>");
    };
    label(&mut svg, x0, y_top_row - 3.0, "TOP");
    label(&mut svg, x0, front_y - 3.0, "FRONT");
    if right.is_some() {
        label(&mut svg, right_x, front_y - 3.0, "RIGHT");
        label(&mut svg, right_x, y_top_row - 3.0, "ISO");
    }

    // Title block: bottom right, 3 columns by 4 rows, notes along the left.
    let bw = 170.0_f64.min(pw - 2.0 * margin);
    let bx = pw - margin - bw;
    let by = ph - margin - block_h;
    let _ = writeln!(
        svg,
        "<g stroke=\"black\" stroke-width=\"0.35\" fill=\"none\"><rect x=\"{bx}\" y=\"{by}\" width=\"{bw}\" height=\"{block_h}\"/></g>"
    );
    let get = |k: &str| esc(info.get(k).map_or("", String::as_str));
    let cell_w = bw / 3.0;
    let row_h = block_h / 4.0;
    let cells: [[(&str, String); 3]; 4] = [
        [("TITLE", get("title")), ("PART NO.", get("part_number")), ("REV", get("revision"))],
        [("MATERIAL", get("material")), ("FINISH", get("finish")), ("QTY", get("quantity"))],
        [("DRAWN BY", get("drawn_by")), ("DATE", get("date")), ("SCALE", scale_name.to_string())],
        [("COMPANY", get("company")), ("UNITS", "mm".to_string()), ("TOLERANCE", get("tolerance"))],
    ];
    for (r, row) in cells.iter().enumerate() {
        for (c, (head, value)) in row.iter().enumerate() {
            let x = bx + c as f64 * cell_w;
            let y = by + r as f64 * row_h;
            let _ = writeln!(
                svg,
                "<rect x=\"{x:.3}\" y=\"{y:.3}\" width=\"{cell_w:.3}\" height=\"{row_h:.3}\" fill=\"none\" stroke=\"black\" stroke-width=\"0.25\"/><text x=\"{:.3}\" y=\"{:.3}\" font-size=\"2\" fill=\"#555\">{head}</text><text x=\"{:.3}\" y=\"{:.3}\" font-size=\"3.4\">{value}</text>",
                x + 1.2,
                y + 2.8,
                x + 1.2,
                y + row_h - 2.0
            );
        }
    }
    let notes = get("notes");
    if !notes.is_empty() {
        let _ = writeln!(svg, "<text x=\"{:.3}\" y=\"{:.3}\" font-size=\"2.4\" fill=\"#555\">NOTES</text>", margin + 3.0, by + 3.0);
        let _ = writeln!(svg, "<text x=\"{:.3}\" y=\"{:.3}\" font-size=\"3\">{notes}</text>", margin + 3.0, by + 8.0);
    }
    let _ = writeln!(
        svg,
        "<text x=\"{:.3}\" y=\"{:.3}\" font-size=\"2\" fill=\"#777\">THIRD ANGLE PROJECTION. DO NOT SCALE DRAWING.</text>",
        margin + 3.0,
        ph - margin - 2.0
    );
    svg.push_str("</svg>\n");

    let mut reply = json!({
        "views": if four { 4 } else { 2 },
        "paper": paper_name,
        "scale": scale_name,
        "size": {"width": fw, "depth": th, "height": fh},
    });
    if let Some(path) = path {
        solidcraft_io::write_atomic(std::path::Path::new(path), svg.as_bytes(), false).map_err(|e| crate::EngineError::Other(e.to_string()))?;
        reply["path"] = json!(path);
    } else {
        reply["svg"] = json!(svg);
    }
    Ok(reply)
}

/// The round walls along Z of the visible bodies (x, y of the axis, diameter), each once.
fn holes_along_z(s: &Session) -> Vec<(f64, f64, f64)> {
    let mut out: Vec<(f64, f64, f64)> = Vec::new();
    let state = s.model.state();
    for body in state.bodies.iter().filter(|b| s.body_visible(&b.name)) {
        for f in 0..body.body.face_count().min(20_000) {
            let Some(solidcraft_kernel::FaceSurface::Cylinder { origin, axis, radius }) = solidcraft_kernel::face_surface(&body.body, f) else {
                continue;
            };
            if axis.vec().z.abs() < 0.99 || !radius.is_finite() || radius <= 0.0 {
                continue;
            }
            let (x, y, d) = (origin.x, origin.y, 2.0 * radius);
            if !out.iter().any(|(a, b, c)| (a - x).abs() < 1e-3 && (b - y).abs() < 1e-3 && (c - d).abs() < 1e-3) {
                out.push((x, y, d));
            }
            if out.len() >= 200 {
                return out;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plate() -> Session {
        let mut s = Session::default();
        s.execute("solid.box", &json!({"length": 100, "width": 60, "height": 20, "body_name": "Plate"})).unwrap();
        s
    }

    #[test]
    fn a_shop_drawing_has_four_views_sizes_and_a_title_block() {
        let mut s = plate();
        let r = s.execute(CMD, &json!({"title": "Base <plate>", "material": "6061", "quantity": 4})).unwrap();
        let svg = r["svg"].as_str().unwrap();
        assert_eq!(r["views"], 4);
        assert!(r["scale"].as_str().is_some_and(|s| svg.contains(s)), "{}", r["scale"]);
        for t in ["TOP", "FRONT", "RIGHT", "ISO", ">100<", ">60<", ">20<", "Base &lt;plate&gt;", "6061", ">4<"] {
            assert!(svg.contains(t), "missing {t}");
        }
        assert!((r["size"]["width"].as_f64().unwrap() - 100.0).abs() < 1e-3);
        assert!((r["size"]["depth"].as_f64().unwrap() - 60.0).abs() < 1e-3, "{}", r["size"]);
    }

    #[test]
    fn a_shop_drawing_gives_each_holes_size_and_position() {
        let mut s = plate();
        s.execute("solid.hole", &json!({"position": [20, 15, 20], "diameter": 6, "depth": 20})).unwrap();
        let r = s.execute(CMD, &json!({})).unwrap();
        let svg = r["svg"].as_str().unwrap();
        assert!(svg.contains("\u{2300}6 ("), "no hole size in the drawing");
    }

    #[test]
    fn a_two_view_drawing_leaves_out_right_and_iso_and_bad_input_is_refused() {
        let mut s = plate();
        let r = s.execute(CMD, &json!({"views": 2, "paper": "a3"})).unwrap();
        let svg = r["svg"].as_str().unwrap();
        assert!(svg.contains("FRONT") && !svg.contains("RIGHT") && !svg.contains("ISO"));
        assert!(s.execute(CMD, &json!({"views": 3})).is_err());
        assert!(s.execute(CMD, &json!({"paper": "napkin"})).is_err());
        assert!(s.execute(CMD, &json!({"title": "x".repeat(201)})).is_err());
        assert!(Session::default().execute(CMD, &json!({})).is_err());
    }
}
