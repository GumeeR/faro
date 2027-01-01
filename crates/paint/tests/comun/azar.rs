//! Páginas al azar con cajas que se mueven unas dentro de otras.

use std::fmt::Write;

use faro_base::Rng;

/// Cómo se ve una caja.
const LOOKS: [&str; 26] = [
    "",
    "background:#eef",
    "background:rgb(0 90 200 / .3);border-radius:12px",
    "box-shadow:3px 4px 9px navy;background:#fff",
    "border:3px dashed green",
    "border:2px solid #a40;border-radius:9px;background:linear-gradient(#fda,#8cf)",
    "opacity:.6",
    "filter:blur(2px)",
    "filter:drop-shadow(4px 4px 3px #006)",
    "transform:translate(5px,3px)",
    "transform:rotate(4deg)",
    "transform:perspective(300px) rotateX(35deg) scale(.9)",
    "clip-path:circle(45%)",
    "clip-path:inset(4px 9px)",
    "mask-image:linear-gradient(#000,transparent)",
    "mask-image:linear-gradient(90deg,#000 40%,transparent);mask-size:40px 30px",
    "backdrop-filter:blur(3px)",
    "backdrop-filter:invert(1);border-radius:8px",
    "mix-blend-mode:multiply;background:#fc9",
    "transform:rotateY(25deg) translateZ(20px);isolation:isolate;background:#efe",
    "background:repeating-linear-gradient(45deg,#fc0 0 6px,#333 6px 12px) 3px 5px/37px 21px",
    "background:radial-gradient(circle at 20px 20px,#fff,#090 40px)",
    "background:linear-gradient(90deg,#e33,#33e);background-attachment:fixed",
    "outline:3px solid #c0c;outline-offset:2px",
    "text-decoration:underline wavy red;text-shadow:1px 2px 2px #888",
    "background:conic-gradient(red,yellow,lime,aqua,blue,magenta,red);border-radius:50%",
];

/// Dónde está.
const PLACES: [&str; 14] = [
    "",
    "",
    "",
    "position:relative;top:5px;left:7px",
    "position:relative;z-index:2",
    "position:relative;z-index:-1",
    "position:sticky;top:6px",
    "position:sticky;bottom:3.5px",
    "position:sticky;top:0;bottom:0;left:4px",
    "position:absolute;left:30px;top:40px;width:120px",
    "position:absolute;right:-20px;bottom:10px;width:90px;z-index:1",
    "position:fixed;top:30px;right:9px;width:80px",
    "float:left;width:45%",
    "margin-left:33.3px",
];

/// Cómo deja ver lo que lleva dentro.
const WINDOWS: [&str; 9] = [
    "overflow:auto;height:90px",
    "overflow:auto;height:150.5px;border:4px solid #55a",
    "overflow:scroll;height:120px;padding:7px;border-radius:14px",
    "overflow:hidden;height:70px",
    "overflow:auto;height:110px;white-space:nowrap",
    "overflow:auto;height:60px;width:210px;white-space:nowrap;overscroll-behavior:contain",
    "overflow:auto;height:100px;direction:rtl;white-space:nowrap",
    "overflow:clip;height:80px",
    "overflow-x:auto;overflow-y:hidden;height:75px;white-space:nowrap",
];

/// El fondo de la página.
const CANVASES: [&str; 8] = [
    "",
    "body{background:#ffe}",
    "body{background:linear-gradient(#fdd,#ddf)}",
    "body{background:repeating-linear-gradient(60deg,#d33 0 30px,#fff 30px 50px,#26c 50px 90px)}",
    "body{background:radial-gradient(#cfc,#99f) 10px 20px/70px 55px}",
    "html{background:#cde}body{background:#fc9}",
    "body{background:linear-gradient(red,yellow) fixed}",
    "html{background:linear-gradient(90deg,#fff,#9cf) 0 0/33px 100% repeat-x}",
];

const WORDS: [&str; 8] = ["Faro", "mueve", "cajas", "unas", "dentro", "de", "otras", "deprisa"];

fn text(rng: &mut Rng, words: i64, out: &mut String) {
    for _ in 0..rng.between(1, words) {
        match rng.below(12) {
            0 => *out += "<b>negrita</b> ",
            1 => *out += "<span style='background:#ff8;border:1px solid #880;border-radius:3px'>marcado</span> ",
            2 => *out += "<span style='position:relative;top:-2px;color:#070'>alto</span> ",
            _ => {
                *out += rng.pick(&WORDS);
                *out += " ";
            }
        }
    }
}

/// Una caja con lo que lleva dentro.
fn block(rng: &mut Rng, depth: usize, out: &mut String) {
    let is_window = rng.chance(if depth < 4 { 0.35 } else { 0.0 });
    let mut style = format!("margin:{}px 0;", [0.0, 4.0, 9.7][rng.below(3)]);
    let look = if rng.chance(0.55) { *rng.pick(&LOOKS) } else { "" };
    let place = *rng.pick(&PLACES);
    let _ = write!(style, "{look};{place};");
    if is_window {
        style += rng.pick(&WINDOWS);
        let _ = write!(out, "<div style=\"{style}\">");
        for _ in 0..rng.between(2, 6) {
            block(rng, depth + 1, out);
        }
        let (width, height) = (rng.between(1, 700), rng.between(1, 500));
        let _ = write!(out, "<p style='width:{width}px;height:{height}px;background:#0002'>final</p></div>");
        return;
    }
    match rng.below(if depth < 4 { 9 } else { 4 }) {
        0 => {
            let _ = write!(style, "height:{}px;", rng.between(10, 160));
            let _ = write!(out, "<div style=\"{style}\"></div>");
        }
        1..4 => {
            let _ = write!(out, "<div style=\"{style}\">");
            text(rng, 40, out);
            *out += "</div>";
        }
        4 => {
            let _ = write!(out, "<div style=\"{style}columns:{};column-gap:14px\">", rng.between(2, 3));
            for _ in 0..rng.between(1, 4) {
                block(rng, depth + 2, out);
            }
            *out += "</div>";
        }
        5 => {
            let _ = write!(out, "<table style=\"{style}border-collapse:collapse\">");
            *out += "<tr><th style='position:sticky;top:0;background:#fd8'>uno<th style='position:sticky;top:0;left:0;background:#8df'>dos";
            for row in 0..rng.between(2, 12) {
                let _ = write!(
                    out,
                    "<tr><td style='border:1px solid #999'>{row}<td style='position:sticky;left:0;background:#efe'>"
                );
                text(rng, 5, out);
            }
            *out += "</table>";
        }
        6 => {
            let _ = write!(
                out,
                "<div style=\"{style}display:flex;gap:6px;perspective:300px{}\">",
                ["", ";transform-style:preserve-3d", ";transform-style:preserve-3d;transform:rotateX(20deg)"]
                    [depth % 3]
            );
            for _ in 0..rng.between(1, 3) {
                *out += *rng.pick(&["<div style='flex:1;transform:rotateY(30deg)'>", "<div style='flex:1'>"]);
                block(rng, depth + 1, out);
                *out += "</div>";
            }
            *out += "</div>";
        }
        7 => {
            let _ = write!(out, "<textarea style=\"{style}width:150px;height:50px\">");
            text(rng, 60, out);
            *out += "</textarea>";
        }
        _ => {
            let _ = write!(out, "<div style=\"{style}\">");
            for _ in 0..rng.between(1, 4) {
                block(rng, depth + 1, out);
            }
            *out += "</div>";
        }
    }
}

/// Una página entera.
pub fn page(rng: &mut Rng) -> String {
    let canvas = rng.pick(&CANVASES);
    let mut out = format!(
        "<!DOCTYPE html><style>body{{margin:{}px;font:13px/1.4 Arial}}div{{box-sizing:border-box}}{canvas}</style>",
        rng.below(9)
    );
    for _ in 0..rng.between(5, 14) {
        block(rng, 0, &mut out);
    }
    let _ = write!(out, "<div style='height:{}px'></div>", rng.between(0, 900));
    out
}
