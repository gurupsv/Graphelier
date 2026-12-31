//! Graphelier · Agentic Workflow IDE — native Rust implementation of the Figma design.

mod app;
mod appicon;
mod brand;
mod canvas;
mod chrome;
mod markdown;
mod mcp;
mod mcplist;
mod ci;
mod config;
mod convert;
#[cfg(test)]
mod doc_check;
mod docs;
mod env;
mod examples;
mod export;
mod folder;
mod fontpage;
mod fonts;
mod highlight;
mod history;
mod icons;
mod importer;
mod json;
mod inspector;
mod interp;
mod profiles;
mod toollib;
mod toolpage;
mod toolparams;
mod toolpkg;
mod toolsync;
mod undo;
#[cfg(test)]
mod ui_tests;
mod venv;
mod layout;
mod library;
mod merge;
mod model;
mod route;
mod nodegen;
mod project;
mod projectdir;
mod pysrc;
mod runner;
mod runtime;
mod runchat;
mod runlog;
mod runpanes;
mod runreport;
mod rundash;
mod runturn;
mod runview;
mod safefs;
mod scrub;
mod select;
mod settings_tab;
mod settings_view;
mod share;
mod sharepage;
mod theme;
mod tints;
mod tooltpl;
mod ui_kit;
mod update;

/// `graphlr --dump file.py` prints the imported graph without opening a window (used by the tests
/// and handy for checking what the importer understood).
fn dump(path: &std::path::Path) -> Result<(), String> {
    use model::{EdgeKind, Kind};
    let src = safefs::read_text(path).map_err(|e| e.to_string())?;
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

/// `graphlr --show-settings` prints the settings file without secret values.
/// `graphlr --check-tools PATH...` / `--update-tools PATH...` see `toolsync::run_cli`.
/// `graphlr --export-project in.graphelier.json out_dir` turns a single-file project into a project folder;
/// `graphlr --convert-project dir [--yes]` see `convert::run_cli`;
/// `graphlr --validate-project dir` loads a folder and lists what is wrong with it. `None` for any other command line.
fn project_cli(args: &[std::ffi::OsString]) -> Option<i32> {
    let cmd = args.get(1)?.to_str()?;
    let path = |i: usize| args.get(i).map(std::path::PathBuf::from);
    match cmd {
        "--export-project" => {
            let (Some(input), Some(out)) = (path(2), path(3)) else {
                eprintln!("usage: graphlr --export-project file.graphelier.json out_dir");
                return Some(2);
            };
            Some(match export_project(&input, &out) {
                Ok(summary) => {
                    println!("{summary}");
                    0
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    1
                }
            })
        }
        // the settings without any secret value: the safe way to look at them (never print settings.json itself)
        "--show-settings" => {
            println!("{}", json::to_string_pretty(&config::load().without_secrets().to_json()));
            Some(0)
        }
        "--check-tools" | "--update-tools" => Some(toolsync::run_cli(cmd == "--update-tools", &args[2..])),
        "--convert-project" => Some(convert::run_cli(&args[2..])),
        "--validate-project" => {
            let Some(p) = path(2) else {
                eprintln!("usage: graphlr --validate-project dir");
                return Some(2);
            };
            Some(match projectdir::read_dir(&projectdir::folder_of(&p)) {
                Ok(o) => {
                    let problems = projectdir::problems(&o);
                    for m in &problems {
                        println!("problem\t{m}");
                    }
                    println!("{}\t{} nodes\t{} edges\t{} files", o.loaded.name, o.loaded.graph.nodes.len(), o.loaded.graph.edges.len(), o.files.len());
                    i32::from(!problems.is_empty())
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    2
                }
            })
        }
        _ => None,
    }
}

fn export_project(input: &std::path::Path, out: &std::path::Path) -> Result<String, String> {
    let text = safefs::read_text(input).map_err(|e| format!("couldn't read {}: {e}", input.display()))?;
    let loaded = project::from_json(&text)?;
    if projectdir::is_project(out) {
        return Err(format!("{} already holds a Graphelier project", out.display()));
    }
    let files = projectdir::to_files(&loaded.graph, &loaded.name, loaded.workspace.as_deref().unwrap_or(""))?;
    // Prove the copy is complete before anything is written: reading it back must give the same module.
    let back = projectdir::from_files(&mut |p| Ok(files.get(p).cloned()))?;
    if export::langgraph_python(&back.loaded.graph, &loaded.name) != export::langgraph_python(&loaded.graph, &loaded.name) {
        return Err("internal error: the folder would not give back the same workflow; nothing was written".into());
    }
    let mut all = files;
    all.extend(runtime::runner_files(&loaded.graph, brand::WRITE));
    all.extend(folder::scaffold_files(&loaded.graph, &loaded.name, brand::WRITE));
    projectdir::write_dir(out, &all, &Default::default())?;
    Ok(format!("wrote {} files to {}", all.len(), out.display()))
}

fn main() -> eframe::Result {
    let args: Vec<_> = std::env::args_os().collect();
    if args.get(1).is_some_and(|a| a == "--export") {
        // `graphlr --export file.py`: print the code Export would write (for checking round trips).
        let Some(path) = args.get(2) else {
            eprintln!("usage: graphlr --export file.py");
            std::process::exit(2);
        };
        let path = std::path::Path::new(path);
        if path.is_dir() || brand::is_manifest(path) {
            // A project folder: print the module generated from it.
            match projectdir::read_dir(&projectdir::folder_of(path)) {
                Ok(o) => {
                    print!("{}", export::langgraph_python(&o.loaded.graph, &o.loaded.name));
                    return Ok(());
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            }
        }
        if path.extension().is_some_and(|e| e == "json") {
            // A Graphelier project: print the module generated from it.
            let loaded = safefs::read_text(path).map_err(|e| e.to_string()).and_then(|t| project::from_json(&t));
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
        let result = safefs::read_text(path)
            .map_err(|e| e.to_string())
            .and_then(|src| importer::import_python(&src, Some(path)));
        match result {
            Ok(imp) => {
                let plan = export::export_plan(&imp.graph, &imp.name, std::path::Path::new("."));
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
    if args.get(1).is_some_and(|a| a == "--version" || a == "-V") {
        println!("{}", brand::version_line());
        return Ok(());
    }
    if let Some(code) = project_cli(&args) {
        std::process::exit(code);
    }
    if args.get(1).is_some_and(|a| a == "--dump") {
        let Some(path) = args.get(2) else {
            eprintln!("usage: graphlr --dump file.py");
            std::process::exit(2);
        };
        if let Err(e) = dump(std::path::Path::new(path)) {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    // Before anything reads the settings. On failure the old folder stays in use. Only for the window: a command such as
    // `--export` in a script leaves the user's folders alone.
    let moved = config::migrate_config_dir();
    if let Err(e) = &moved {
        eprintln!("warning: {e}");
    }
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Graphelier") // the first frame adds the workflow's name (`app::sync_title`)
        .with_inner_size([1440.0, 920.0])
        .with_min_inner_size([1100.0, 640.0]);
    // Without this eframe shows its own icon. The appearance is not known yet: the first frame corrects it.
    if let Some(icon) = appicon::window_icon(true) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        // winit's default macOS menu quits with `terminate:`, which ends the process without a close request, so unsaved
        // work would be lost. Without the menu, Cmd+Q arrives as a key and `App::app_ui` closes the window.
        #[cfg(target_os = "macos")]
        event_loop_builder: Some(Box::new(|builder| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            builder.with_default_menu(false);
        })),
        ..Default::default()
    };
    let result = eframe::run_native(
        "Graphelier",
        options,
        Box::new(|cc| {
            let mut app = app::App::new();
            // Before the first frame, so that it already has the heavier families and the chosen fonts.
            app.apply_fonts(&cc.egui_ctx, 0.0);
            app.offer_examples(0.0);
            app.tell_about_folder(moved, 0.0);
            // Also before the first frame: opening a file fits the graph to the window, in points of the chosen size.
            theme::apply_size(&cc.egui_ctx, app.config.text_size);
            let args: Vec<_> = std::env::args_os().collect();
            // `graphlr path/to/graph.py` opens that file straight away.
            if let Some((front, paths)) = update::reopen_args(&args) {
                app.reopen(front, paths, 0.0);
            } else if let Some(path) = args.get(1) {
                app.import_file(std::path::Path::new(path), 0.0);
            }
            Ok(Box::new(app))
        }),
    );
    safefs::remove_runtime_dir();
    update::relaunch();
    result
}
