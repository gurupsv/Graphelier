//! Relay · Agentic Workflow IDE — native Rust implementation of the Figma design.

mod app;
mod canvas;
mod chrome;
mod docs;
mod env;
mod export;
mod history;
mod icons;
mod importer;
mod json;
mod inspector;
mod layout;
mod library;
mod model;
mod nodegen;
mod project;
mod pysrc;
mod runner;
mod runlog;
mod runpanes;
mod runreport;
mod runturn;
mod runview;
mod scrub;
mod settings_view;
mod theme;
mod tooltpl;
mod ui_kit;

/// `relay --dump file.py` prints the imported graph without opening a window (used by the tests
/// and handy for checking what the importer understood).
fn dump(path: &std::path::Path) -> Result<(), String> {
    use model::{EdgeKind, Kind};
    let src = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let imp = importer::import_python(&src, Some(path))?;
    let g = &imp.graph;
    let name = |id| {
        g.node(id).map_or("?".to_string(), |n| match n.kind {
            Kind::Start => "__start__".into(),
            Kind::End => "__end__".into(),
            _ => n.ident.clone(),
        })
    };
    println!("name\t{}", imp.name);
    for n in &g.nodes {
        println!("node\t{}\t{}", name(n.id), n.kind.label());
    }
    // Flatten routers: `a -> router -> b` is reported as the conditional edge `a -> b`.
    for e in &g.edges {
        let from = g.node(e.from).map(|n| n.kind);
        if from == Some(Kind::Conditional) {
            continue;
        }
        let kind = match e.kind {
            EdgeKind::Static => "static",
            EdgeKind::Join => "join",
            EdgeKind::Dynamic => "dynamic",
        };
        if g.node(e.to).map(|n| n.kind) == Some(Kind::Conditional) {
            for o in g.edges.iter().filter(|o| o.from == e.to) {
                println!("edge\t{}\t{}\tconditional", name(e.from), name(o.to));
            }
        } else {
            println!("edge\t{}\t{}\t{kind}", name(e.from), name(e.to));
        }
    }
    for w in &imp.warnings {
        println!("warn\t{w}");
    }
    Ok(())
}

fn main() -> eframe::Result {
    let args: Vec<_> = std::env::args_os().collect();
    if args.get(1).is_some_and(|a| a == "--export") {
        // `relay --export file.py`: print the code Export would write (for checking round trips).
        let Some(path) = args.get(2) else {
            eprintln!("usage: relay --export file.py");
            std::process::exit(2);
        };
        let path = std::path::Path::new(path);
        if path.extension().is_some_and(|e| e == "json") {
            // A Relay project: print the module generated from it.
            let loaded = std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|t| project::from_json(&t));
            match loaded {
                Ok(l) => {
                    print!("{}", export::langgraph_python(&l.graph, &l.name));
                    return Ok(());
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            }
        }
        let result = std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|src| importer::import_python(&src, Some(path)));
        match result {
            Ok(imp) => {
                let plan = export::plan(&imp.graph, &imp.name, std::path::Path::new("."));
                eprintln!("{} ({})", plan.path.display(), plan.note);
                print!("{}", plan.code);
                return Ok(());
            }
            Err(e) => {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        }
    }
    if args.get(1).is_some_and(|a| a == "--dump") {
        let Some(path) = args.get(2) else {
            eprintln!("usage: relay --dump file.py");
            std::process::exit(2);
        };
        if let Err(e) = dump(std::path::Path::new(path)) {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Relay · Support ops")
            .with_inner_size([1440.0, 920.0])
            .with_min_inner_size([1100.0, 640.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Relay",
        options,
        Box::new(|cc| {
            let mut style = (*cc.egui_ctx.global_style()).clone();
            style.spacing.item_spacing = egui::vec2(8.0, 6.0);
            cc.egui_ctx.set_global_style(style);
            let mut v = egui::Visuals::light();
            v.override_text_color = None;
            v.selection.bg_fill = theme::PRIMARY_SOFT;
            v.selection.stroke = egui::Stroke::new(1.0, theme::PRIMARY);
            v.extreme_bg_color = theme::WHITE;
            v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, theme::BORDER);
            v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, theme::LABEL_BORDER);
            cc.egui_ctx.set_visuals(v);
            let mut app = app::App::new();
            // `relay path/to/graph.py` opens that file straight away.
            if let Some(path) = std::env::args_os().nth(1) {
                app.import_file(std::path::Path::new(&path), 0.0);
            }
            Ok(Box::new(app))
        }),
    )
}
