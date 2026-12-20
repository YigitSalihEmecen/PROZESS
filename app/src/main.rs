mod engine;
mod mcp;
mod ui;

fn load_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let sys = |p: &str| std::fs::read(p).ok();
    let add = |fonts: &mut egui::FontDefinitions, key: &str, data: Option<Vec<u8>>, family: egui::FontFamily, front: bool| {
        if let Some(d) = data {
            fonts.font_data.insert(key.into(), std::sync::Arc::new(egui::FontData::from_owned(d)));
            let list = fonts.families.entry(family).or_default();
            if front { list.insert(0, key.into()) } else { list.push(key.into()) }
        }
    };
    add(&mut fonts, "din", sys("/System/Library/Fonts/Supplemental/DIN Alternate Bold.ttf"), egui::FontFamily::Proportional, true);
    add(&mut fonts, "sfmono", sys("/System/Library/Fonts/SFNSMono.ttf"), egui::FontFamily::Monospace, true);
    add(&mut fonts, "black", sys("/System/Library/Fonts/Supplemental/Arial Black.ttf"), egui::FontFamily::Name("display".into()), true);
    add(&mut fonts, "dincond", sys("/System/Library/Fonts/Supplemental/DIN Condensed Bold.ttf"), egui::FontFamily::Name("cond".into()), true);
    // fallbacks so custom families always resolve (symbols like ▾ ◆ ‹ ›)
    let prop = fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
    let shift = egui::FontTweak { y_offset_factor: 0.23, ..Default::default() };
    if let Some(d) = fonts.font_data.get("dincond").cloned() {
        fonts.font_data.insert("dincond".into(), std::sync::Arc::new((*d).clone().tweak(shift.clone())));
    }
    for fam in ["display", "cond"] {
        for f in &prop {
            let key = if fam == "cond" {
                let Some(d) = fonts.font_data.get(f).cloned() else { continue };
                let k = format!("{f}-cond");
                fonts.font_data.insert(k.clone(), std::sync::Arc::new((*d).clone().tweak(shift.clone())));
                k
            } else {
                f.clone()
            };
            let list = fonts.families.entry(egui::FontFamily::Name(fam.into())).or_default();
            if !list.contains(&key) {
                list.push(key);
            }
        }
    }
    ctx.set_fonts(fonts);
}

struct StderrLog;
impl log::Log for StderrLog {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!("[{}] {}: {}", r.level(), r.target(), r.args());
        }
    }
    fn flush(&self) {}
}

fn main() -> eframe::Result {
    let _ = log::set_logger(&StderrLog).map(|()| log::set_max_level(log::LevelFilter::Info));
    let engine = engine::Engine::start();
    let port = mcp::serve(engine.clone());
    match port {
        Some(p) => eprintln!("Prozess MCP server: http://127.0.0.1:{p}/mcp"),
        None => eprintln!("Prozess MCP server could not bind a port"),
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Prozess")
            .with_inner_size([1500.0, 940.0])
            .with_min_inner_size([1240.0, 800.0])
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false),
        ..Default::default()
    };
    let r = eframe::run_native(
        "Prozess",
        options,
        Box::new(move |cc| {
            load_fonts(&cc.egui_ctx);
            cc.egui_ctx.set_visuals(egui::Visuals::light());
            let ctx = cc.egui_ctx.clone();
            *engine.repaint.lock().unwrap() = Some(Box::new(move || ctx.request_repaint()));
            Ok(Box::new(ui::App::new(engine)))
        }),
    );
    eprintln!("Prozess: window event loop ended ({r:?})");
    r
}
