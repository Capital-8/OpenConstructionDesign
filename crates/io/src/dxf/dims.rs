// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Pictures of dimensions whose file brings none. CAD stores each DIMENSION with an anonymous
//! block that shows it; many other writers store the measured points only. Linear, aligned,
//! radius and diameter dimensions get such a block here, drawn from their points and dimension
//! style; the other kinds stay as they are and the import names them.

use std::collections::{HashMap, HashSet};

use super::expand::extra_f;
use super::{Block, Common, DxfDocument, Entity, Line, MText, Pair};

type P = [f64; 2];

fn at(p: P, d: P, k: f64) -> P {
    [p[0] + d[0] * k, p[1] + d[1] * k]
}

fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn unit(a: P, b: P) -> Option<(P, f64)> {
    let d = [b[0] - a[0], b[1] - a[1]];
    let l = d[0].hypot(d[1]);
    (l.is_finite() && l > 1e-12).then(|| ([d[0] / l, d[1] / l], l))
}

/// Point of codes `x`, `x + 10`, when the record has both.
fn point(rec: &[Pair], x: i32) -> Option<P> {
    let v = |c| Some(extra_f(rec, c, f64::NAN)).filter(|v| v.is_finite());
    Some([v(x)?, v(x + 10)?])
}

fn is_dim(e: &Entity) -> bool {
    matches!(e, Entity::Unknown(r) if r.first().is_some_and(|p| p.value == "DIMENSION"))
}

/// Gives every dimension without a picture block of its own one, where its kind can be drawn.
pub(super) fn complete(doc: &mut DxfDocument) {
    if !doc.entities.iter().chain(doc.blocks.iter().flat_map(|b| &b.entities)).any(is_dim) {
        return;
    }
    let known: HashSet<String> = doc.blocks.iter().map(|b| b.name.to_uppercase()).collect();
    let mut made: Vec<Block> = vec![];
    let mut n = 0usize;
    // the lists leave the document while the styles and tables in it are read
    let mut lists: Vec<Vec<Entity>> = doc.blocks.iter_mut().map(|b| std::mem::take(&mut b.entities)).collect();
    lists.push(std::mem::take(&mut doc.entities));
    let styles = Styles::of(doc);
    for e in lists.iter_mut().flatten().filter(|e| is_dim(e)) {
        let Entity::Unknown(r) = e else { continue };
        if r.iter().any(|p| p.code == 2 && known.contains(&p.value.trim().to_uppercase())) {
            continue;
        }
        let Some(entities) = picture(r, &styles) else { continue };
        let name = loop {
            n += 1;
            let name = format!("*D{n}");
            if !known.contains(&name) {
                break name;
            }
        };
        // in its place among the common dimension data, for a record written back to a file
        match r.iter().position(|p| p.code == 2) {
            Some(i) => r[i].value = name.clone(),
            None => {
                let i = r.iter().position(|p| p.code == 100 && p.value.trim() == "AcDbDimension");
                let i = i.or_else(|| r.iter().position(|p| p.code == 8)).unwrap_or(0);
                r.insert(i + 1, Pair::new(2, name.clone()));
            }
        }
        let mut b = Block::new(name);
        b.flags = 1;
        b.entities = entities;
        made.push(b);
    }
    drop(styles);
    doc.entities = lists.pop().unwrap_or_default();
    for (b, l) in doc.blocks.iter_mut().zip(lists) {
        b.entities = l;
    }
    doc.blocks.extend(made);
}

struct Styles<'a> {
    doc: &'a DxfDocument,
    by: HashMap<String, &'a [Pair]>,
    /// Block names by the handle of their record.
    blocks: HashMap<String, &'a str>,
    imperial: bool,
}

impl<'a> Styles<'a> {
    fn of(doc: &'a DxfDocument) -> Styles<'a> {
        let text = |r: &'a [Pair], c: i32| r.iter().skip(1).find(|p| p.code == c).map(|p| p.value.trim());
        let table = |name: &'static str| {
            doc.other_tables.iter().filter(move |t| t.name.eq_ignore_ascii_case(name)).flat_map(|t| &t.entries)
        };
        Styles {
            doc,
            by: table("DIMSTYLE").filter_map(|r| Some((text(r, 2)?.to_uppercase(), r.as_slice()))).collect(),
            blocks: table("BLOCK_RECORD").filter_map(|r| Some((text(r, 5)?.to_uppercase(), text(r, 2)?))).collect(),
            imperial: doc.measurement().map_or(matches!(doc.insunits(), 1 | 2), |m| m == 0),
        }
    }
}

/// The dimension variables one record is drawn with: its own overrides, its style, the header
/// when the file has no such style, then the default of the format.
struct Vars<'a> {
    st: &'a Styles<'a>,
    over: Vec<&'a Pair>,
    style: Option<&'a [Pair]>,
}

impl<'a> Vars<'a> {
    fn of(rec: &'a [Pair], st: &'a Styles<'a>) -> Vars<'a> {
        // extended data: 1000 DSTYLE, 1002 {, then (1070 variable, value) pairs, 1002 }
        let mut over = vec![];
        if let Some(k) = rec.iter().position(|p| p.code == 1000 && p.value.trim() == "DSTYLE") {
            over = rec[k + 1..].iter().skip(1).take_while(|p| p.code != 1002).collect();
        }
        let name = rec.iter().find(|p| p.code == 3).map_or("STANDARD".into(), |p| p.value.trim().to_uppercase());
        Vars { st, over, style: st.by.get(&name).copied() }
    }

    fn raw(&self, code: i32) -> Option<&'a str> {
        let over = self.over.chunks(2).find(|c| c.len() == 2 && c[0].value.trim() == code.to_string());
        if let Some(c) = over {
            return Some(c[1].value.trim());
        }
        self.style?.iter().skip(1).find(|p| p.code == code).map(|p| p.value.trim())
    }

    /// The value and whether the file states it.
    fn stated(&self, code: i32, header: &str, dflt: f64) -> (f64, bool) {
        let head = || {
            let p = [40, 70].iter().find_map(|c| self.st.doc.header_pair(header, *c))?;
            Some(p.value.trim())
        };
        let v = self.raw(code).or_else(|| if self.style.is_none() { head() } else { None });
        match v.and_then(ddc_model::parse_invariant).filter(|v| v.is_finite()) {
            Some(v) => (v, true),
            None => (dflt, false),
        }
    }

    fn num(&self, code: i32, header: &str, metric: f64, imperial: f64) -> f64 {
        self.stated(code, header, if self.st.imperial { imperial } else { metric }).0
    }

    fn color(&self, code: i32, header: &str) -> Option<i32> {
        Some(self.num(code, header, 0.0, 0.0) as i32).filter(|c| (0..=256).contains(c))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Head {
    Arrow,
    Tick,
    None,
}

/// Lengths of the style in drawing units, for a dimension `len` long.
struct Sizes {
    text: f64,
    arrow: f64,
    /// Gap between the measured point and its extension line, and the tail past the dimension line.
    off: f64,
    ext: f64,
    gap: f64,
    head: Head,
}

fn sizes(v: &Vars, len: f64) -> Option<Sizes> {
    let k = match v.num(40, "$DIMSCALE", 1.0, 1.0) {
        k if k > 0.0 => k,
        _ => 1.0,
    };
    let (mut text, stated) = v.stated(140, "$DIMTXT", if v.st.imperial { 0.18 } else { 2.5 });
    text *= k;
    let mut s = Sizes {
        text,
        arrow: v.num(41, "$DIMASZ", 2.5, 0.18) * k,
        off: v.num(42, "$DIMEXO", 0.625, 0.0625) * k,
        ext: v.num(44, "$DIMEXE", 1.25, 0.18) * k,
        gap: v.num(147, "$DIMGAP", 0.625, 0.09).abs() * k,
        head: Head::Arrow,
    };
    // a size the file does not state must not bury a drawing made in metres
    let most = len / 5.0;
    if !stated && s.text > most {
        let f = most / s.text;
        for x in [&mut s.text, &mut s.arrow, &mut s.off, &mut s.ext, &mut s.gap] {
            *x *= f;
        }
    }
    let tick = v.num(142, "$DIMTSZ", 0.0, 0.0) * k;
    let block = v.raw(342).and_then(|h| v.st.blocks.get(&h.to_uppercase())).map(|n| n.to_uppercase());
    let named = |w: &str| block.as_deref().is_some_and(|b| b.contains(w));
    if tick > 0.0 {
        (s.head, s.arrow) = (Head::Tick, tick * 2.0);
    } else if named("TICK") || named("OBLIQUE") {
        s.head = Head::Tick;
    } else if named("NONE") || s.arrow <= 0.0 {
        s.head = Head::None;
    }
    let ok = [s.text, s.arrow, s.off, s.ext, s.gap].iter().all(|x| x.is_finite());
    (ok && s.text > 0.0).then_some(s)
}

fn common(color: Option<i32>) -> Common {
    Common { color, ..Default::default() }
}

fn line(out: &mut Vec<Entity>, color: Option<i32>, a: P, b: P) {
    out.push(Entity::Line(Line { common: common(color), start: [a[0], a[1], 0.0], end: [b[0], b[1], 0.0] }));
}

/// The end mark at `tip`; `d` runs from the tip along the arrow.
fn head(out: &mut Vec<Entity>, color: Option<i32>, s: &Sizes, tip: P, d: P) {
    let n = [-d[1], d[0]];
    match s.head {
        Head::None => {}
        Head::Tick => {
            let h = s.arrow / 2.0;
            let (u, n) = if d[0] < -1e-9 || (d[0].abs() <= 1e-9 && d[1] < 0.0) { ([-d[0], -d[1]], [-n[0], -n[1]]) } else { (d, n) };
            line(out, color, at(at(tip, u, -h), n, -h), at(at(tip, u, h), n, h));
        }
        Head::Arrow => {
            let base = at(tip, d, s.arrow);
            let (a, b) = (at(base, n, s.arrow / 6.0), at(base, n, -s.arrow / 6.0));
            let mut r = vec![Pair::new(0, "SOLID"), Pair::new(8, "0")];
            r.extend(color.map(|c| Pair::new(62, c.to_string())));
            for (i, p) in [a, b, tip, tip].iter().enumerate() {
                r.push(Pair::new(10 + i as i32, p[0].to_string()));
                r.push(Pair::new(20 + i as i32, p[1].to_string()));
            }
            out.push(Entity::Unknown(r));
        }
    }
}

/// The figure as the style writes it: precision, rounding, zeros, decimal mark, feet and inches.
fn figure(v: &Vars, len: f64, paper: bool) -> String {
    let mut x = len * match v.num(144, "$DIMLFAC", 1.0, 1.0) {
        k if k > 0.0 => k,
        // a negative factor is meant for sheets only
        k if k < 0.0 && paper => -k,
        _ => 1.0,
    };
    let round = v.num(45, "$DIMRND", 0.0, 0.0);
    if round > 0.0 {
        x = (x / round).round() * round;
    }
    let dec = v.num(271, "$DIMDEC", 2.0, 4.0).clamp(0.0, 8.0) as usize;
    let zeros = v.num(78, "$DIMZIN", 8.0, 0.0) as i64;
    let kind = v.num(277, "$DIMLUNIT", 2.0, 2.0) as i64;
    if matches!(kind, 4 | 5) {
        let den = 1u64 << dec;
        let all = (x * den as f64).round() as u64;
        let (whole, mut top, mut low) = (all / den, all % den, den);
        while top > 0 && top % 2 == 0 {
            (top, low) = (top / 2, low / 2);
        }
        let part = |w: u64| if top > 0 { format!("{w} {top}/{low}") } else { w.to_string() };
        return if kind == 4 { format!("{}'-{}\"", whole / 12, part(whole % 12)) } else { part(whole) };
    }
    let decimal = |x: f64| {
        let mut s = format!("{x:.dec$}");
        if zeros & 8 != 0 && s.contains('.') {
            s.truncate(s.trim_end_matches('0').trim_end_matches('.').len());
        }
        if zeros & 4 != 0 && s.starts_with("0.") {
            s.remove(0);
        }
        let mark = u32::try_from(v.num(278, "$DIMDSEP", 46.0, 46.0) as i64).ok().and_then(char::from_u32);
        s.replace('.', &mark.filter(|c| !c.is_control()).unwrap_or('.').to_string())
    };
    if kind == 3 {
        let feet = (x / 12.0 + 1e-9).floor();
        return format!("{feet}'-{}\"", decimal((x - feet * 12.0).max(0.0)));
    }
    decimal(x)
}

/// The text shown: the author's own words, with the figure in place of `<>`.
fn caption(rec: &[Pair], v: &Vars, sign: &str, len: f64) -> String {
    let own = rec.iter().find(|p| p.code == 1).map_or("", |p| p.value.as_str());
    let paper = rec.iter().any(|p| p.code == 67 && p.value.trim() == "1");
    let value = || {
        let post = v.raw(3).unwrap_or("").split("[]").next().unwrap_or("").to_string();
        let n = format!("{sign}{}", figure(v, len, paper));
        if post.contains("<>") { post.replace("<>", &n) } else { n + &post }
    };
    match own {
        "" => value(),
        // one space: the author hides the text
        t if t.trim().is_empty() => String::new(),
        t if t.contains("<>") => t.replace("<>", &value()),
        t => t.to_string(),
    }
}

fn picture(rec: &[Pair], st: &Styles) -> Option<Vec<Entity>> {
    // the points are world ones, the middle of the text is in the plane of the record
    let flip = super::expand::flip_of(&Common { extra: rec.to_vec(), ..Default::default() })?;
    // zeros nobody placed by hand (flag 128) are a point the writer left out
    let placed = extra_f(rec, 70, 0.0) as i64 & 128 != 0;
    let mid = point(rec, 11).filter(|p| placed || *p != [0.0, 0.0]).map(|p| if flip { [-p[0], p[1]] } else { p });
    let v = Vars::of(rec, st);
    let (cd, ce, ct) = (v.color(176, "$DIMCLRD"), v.color(177, "$DIMCLRE"), v.color(178, "$DIMCLRT"));
    let mut out = vec![];
    let (u, len, s, middle, words);
    match extra_f(rec, 70, 0.0) as i64 & 7 {
        kind @ (0 | 1) => {
            let (on, a, b) = (point(rec, 10)?, point(rec, 13)?, point(rec, 14)?);
            let dir = if kind == 1 {
                unit(a, b)?.0
            } else {
                let (s, c) = extra_f(rec, 50, 0.0).to_radians().sin_cos();
                if flip { [-c, s] } else { [c, s] }
            };
            let n = [-dir[1], dir[0]];
            let foot = |p: P| at(p, n, dot([on[0] - p[0], on[1] - p[1]], n));
            let (fa, fb) = (foot(a), foot(b));
            (u, len) = unit(fa, fb)?;
            s = sizes(&v, len)?;
            for (p, f, off) in [(a, fa, 75), (b, fb, 76)] {
                if v.num(off, "", 0.0, 0.0) != 0.0 {
                    continue;
                }
                if let Some((d, l)) = unit(p, f).filter(|x| x.1 > s.off) {
                    line(&mut out, ce, at(p, d, s.off), at(p, d, l + s.ext));
                }
            }
            line(&mut out, cd, fa, fb);
            // arrows that do not fit between the lines point at them from outside
            let k = if s.head == Head::Arrow && len < 2.0 * s.arrow { -1.0 } else { 1.0 };
            head(&mut out, cd, &s, fa, [u[0] * k, u[1] * k]);
            head(&mut out, cd, &s, fb, [-u[0] * k, -u[1] * k]);
            middle = [(fa[0] + fb[0]) / 2.0, (fa[1] + fb[1]) / 2.0];
            words = caption(rec, &v, "", len);
        }
        kind @ (3 | 4) => {
            // 10: the centre, or the far end of the diameter; 15: the point on the curve
            let (a, b) = (point(rec, 10)?, point(rec, 15)?);
            (u, len) = unit(a, b)?;
            s = sizes(&v, len)?;
            line(&mut out, cd, a, b);
            head(&mut out, cd, &s, b, [-u[0], -u[1]]);
            if kind == 3 {
                head(&mut out, cd, &s, a, u);
            }
            middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            words = caption(rec, &v, if kind == 3 { "\u{2300}" } else { "R" }, len);
        }
        _ => return None,
    }
    if !words.is_empty() {
        // read from below or from the right
        let r = if u[0] < -1e-9 || (u[0].abs() <= 1e-9 && u[1] < 0.0) { [-u[0], -u[1]] } else { u };
        let c = mid.unwrap_or_else(|| at(middle, [-r[1], r[0]], s.gap + s.text / 2.0));
        out.push(Entity::MText(MText {
            common: common(ct),
            pos: [c[0], c[1], 0.0],
            height: s.text,
            text: words,
            rotation: r[1].atan2(r[0]).to_degrees(),
            attach: Some(5),
            ..Default::default()
        }));
    }
    Some(out)
}
