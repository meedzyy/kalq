#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, Mutex,
    },
};
use tauri::{
    menu::{Menu, MenuItem, Submenu},
    Manager, WebviewUrl, WebviewWindowBuilder,
};
use tauri_plugin_dialog::DialogExt;

static NEXT_WINDOW: AtomicUsize = AtomicUsize::new(0);

/// The current project window (there is at most one).
fn current_window(app: &tauri::AppHandle) -> Option<tauri::WebviewWindow> {
    app.webview_windows().into_values().next()
}

type Reply = mpsc::Sender<Result<String, String>>;
struct Server(mpsc::Sender<(PathBuf, Reply)>);
struct Projects {
    recent: Vec<PathBuf>,
    config: PathBuf,
}

fn remember(recent: &mut Vec<PathBuf>, path: PathBuf) {
    recent.retain(|p| p != &path);
    recent.insert(0, path);
    recent.truncate(10);
}

/// Resolve a folder the user picked to a project root: the folder itself if it holds
/// `project.yaml`, else its single child project (preferring `kalq-project`, as in the examples).
fn project_root(picked: &Path) -> Result<PathBuf, String> {
    if picked.join("project.yaml").is_file() {
        return Ok(picked.to_path_buf());
    }
    let preferred = picked.join("kalq-project");
    if preferred.join("project.yaml").is_file() {
        return Ok(preferred);
    }
    let mut found: Vec<PathBuf> = std::fs::read_dir(picked)
        .map_err(|e| format!("Can't read {}: {e}", picked.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join("project.yaml").is_file())
        .collect();
    found.sort();
    match found.len() {
        1 => Ok(found.remove(0)),
        0 => Err(format!(
            "\"{}\" isn't a Kalq project: it has no project.yaml.\n\nChoose the folder that contains project.yaml, or use File → New Project… to make one here.",
            picked.display()
        )),
        _ => Err(format!(
            "\"{}\" contains several Kalq projects:\n{}\n\nOpen one of them directly.",
            picked.display(),
            found
                .iter()
                .map(|p| format!("• {}", p.file_name().unwrap_or_default().to_string_lossy()))
                .collect::<Vec<_>>()
                .join("\n")
        )),
    }
}

/// The project shown in the window: the most recently opened one.
fn current_project(app: &tauri::AppHandle) -> Option<PathBuf> {
    app.state::<Mutex<Projects>>()
        .lock()
        .unwrap()
        .recent
        .first()
        .cloned()
}

/// Register `file` as a table of `project` without copying it (large files stay where they are).
fn link_file(project: &Path, file: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut ctx = kalq_cli::ops::Ctx::open(project, &kalq_engine::EngineConfig::default(), false)?;
    kalq_cli::ops::import(
        &mut ctx,
        &kalq_cli::ops::ImportArgs {
            path: file.to_string_lossy().into_owned(),
            link: true,
            ..Default::default()
        },
    )?;
    Ok(())
}

fn worker() -> Server {
    let (tx, rx) = mpsc::channel::<(PathBuf, Reply)>();
    // The same 8 MiB as the command-line programs (Windows gives a thread 1 MiB by default).
    let spawned = std::thread::Builder::new().stack_size(kalq_engine::MAIN_STACK_BYTES);
    spawned
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_stack_size(kalq_engine::MAIN_STACK_BYTES)
                .enable_all()
                .build()
                .expect("server runtime");
            let mut active: Option<tokio::task::JoinHandle<()>> = None;
            for (path, reply) in rx {
                let result = runtime
                    .block_on(kalq_server::start(&path, 0))
                    .map(|(addr, token, task)| {
                        if let Some(old) = active.replace(task) {
                            old.abort();
                        }
                        let url = format!("http://{addr}/?token={token}");
                        println!("{url}");
                        url
                    })
                    .map_err(|e| e.to_string());
                let _ = reply.send(result);
            }
            if let Some(task) = active {
                task.abort();
            }
        })
        .expect("server thread");
    Server(tx)
}

/// Make the sample project if it is not there. The work (a first import) runs on a thread of
/// its own with 8 MiB, not on the window's thread, which Windows gives only 1 MiB.
fn sample(dir: &Path) -> Result<PathBuf, Box<dyn std::error::Error>> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(kalq_engine::MAIN_STACK_BYTES)
            .spawn_scoped(scope, || make_sample(dir).map_err(|e| e.to_string()))?
            .join()
            .map_err(|_| "the sample project could not be made".to_string())?
            .map_err(Into::into)
    })
}

fn make_sample(dir: &Path) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let path = dir.join("Getting Started");
    if !path.join("project.yaml").exists() {
        std::fs::create_dir_all(&path)?;
        kalq_cli::ops::init(&path, Some("Getting Started"))?;
        let csv = path.join("sales.csv");
        std::fs::write(&csv, include_bytes!("../../assets/sales.csv"))?;
        let mut ctx =
            kalq_cli::ops::Ctx::open(&path, &kalq_engine::EngineConfig::default(), false)?;
        kalq_cli::ops::import(
            &mut ctx,
            &kalq_cli::ops::ImportArgs {
                path: csv.to_string_lossy().into_owned(),
                name: Some("Sales".into()),
                ..Default::default()
            },
        )?;
    }
    Ok(path)
}

fn menu(app: &tauri::AppHandle) -> tauri::Result<()> {
    let item =
        |id: String, label: &str, key: Option<&str>| MenuItem::with_id(app, id, label, true, key);
    let recent = Submenu::new(app, "Recent Projects", true)?;
    for (i, path) in app
        .state::<Mutex<Projects>>()
        .lock()
        .unwrap()
        .recent
        .iter()
        .enumerate()
    {
        recent.append(&item(
            format!("recent:{i}"),
            &path.display().to_string(),
            None::<&str>,
        )?)?;
    }
    let file = Submenu::with_items(
        app,
        "File",
        true,
        &[
            &item("open".into(), "Open Project Folder…", Some("CmdOrCtrl+O"))?,
            &item("new".into(), "New Project…", Some("CmdOrCtrl+N"))?,
            &item("link".into(), "Link Data File…", Some("CmdOrCtrl+Shift+L"))?,
            &recent,
            &item("quit".into(), "Quit", Some("CmdOrCtrl+Q"))?,
        ],
    )?;
    let view = Submenu::with_items(
        app,
        "View",
        true,
        &[&item("reload".into(), "Reload", Some("CmdOrCtrl+R"))?],
    )?;
    #[cfg(debug_assertions)]
    view.append(&item(
        "devtools".into(),
        "Toggle DevTools",
        Some("CmdOrCtrl+Alt+I"),
    )?)?;
    let help = Submenu::with_items(
        app,
        "Help",
        true,
        &[&item("about".into(), "About", None::<&str>)?],
    )?;
    #[cfg(target_os = "macos")]
    let bar = {
        // macOS reserves the first submenu for the application menu.
        let application = Submenu::with_items(
            app,
            app.config().product_name.as_deref().unwrap_or_default(),
            true,
            &[
                &item("about".into(), "About", None)?,
                &item("quit".into(), "Quit", None)?,
            ],
        )?;
        Menu::with_items(app, &[&application, &file, &view, &help])?
    };
    #[cfg(not(target_os = "macos"))]
    let bar = Menu::with_items(app, &[&file, &view, &help])?;
    app.set_menu(bar)?;
    Ok(())
}

fn open(app: &tauri::AppHandle, path: PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    let path = kalq_engine::paths::canonical(&path)?;
    // Preserve the typed project error before the worker serialises errors for its channel.
    kalq_server::SourceProject::load(&path)?;
    let (tx, rx) = mpsc::channel();
    app.state::<Server>().0.send((path.clone(), tx))?;
    let url: tauri::Url = rx.recv()?.map_err(std::io::Error::other)?.parse()?;
    // Each replacement gets a new immutable allowed origin, revoking the old server.
    // Window destruction is asynchronous, so a reused label can still be registered when
    // the replacement is built: give every project window a fresh label, build it first
    // (keeping the old window's frame), then destroy the old ones.
    let old: Vec<_> = app.webview_windows().into_values().collect();
    let frame = old.first().and_then(|w| {
        let scale = w.scale_factor().ok()?;
        Some((
            w.inner_size().ok()?.to_logical::<f64>(scale),
            w.outer_position().ok()?.to_logical::<f64>(scale),
        ))
    });
    let label = format!("project-{}", NEXT_WINDOW.fetch_add(1, Ordering::Relaxed));
    let origin = url.origin();
    let mut builder = WebviewWindowBuilder::new(app, label, WebviewUrl::External(url))
        .title(app.config().product_name.as_deref().unwrap_or_default())
        .on_navigation(move |url| url.origin() == origin)
        .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny);
    builder = match frame {
        Some((size, pos)) => builder
            .inner_size(size.width, size.height)
            .position(pos.x, pos.y),
        None => builder.inner_size(1280., 820.),
    };
    builder.build()?;
    for w in old {
        w.destroy()?;
    }
    {
        let state = app.state::<Mutex<Projects>>();
        let mut state = state.lock().unwrap();
        remember(&mut state.recent, path);
        std::fs::write(&state.config, serde_json::to_vec_pretty(&state.recent)?)?;
    }
    menu(app)?;
    Ok(())
}

fn report(app: &tauri::AppHandle, error: impl std::fmt::Display) {
    app.dialog()
        .message(error.to_string())
        .title("Project error")
        .show(|_| {});
}

// Keep automated debug smoke launches isolated from the user's projects.
fn storage_dir(app: &tauri::AppHandle, config: bool) -> tauri::Result<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(root) = std::env::var_os("KALQ_DESKTOP_TEST_DIR") {
        return Ok(PathBuf::from(root).join(if config { "config" } else { "data" }));
    }
    if config {
        app.path().app_config_dir()
    } else {
        app.path().app_data_dir()
    }
}

fn main() {
    #[cfg(debug_assertions)]
    if std::env::var_os("KALQ_DESKTOP_SMOKE_ONLY").is_some() {
        let root = PathBuf::from(
            std::env::var_os("KALQ_DESKTOP_TEST_DIR").expect("isolated smoke directory"),
        );
        let server = worker();
        let (tx, rx) = mpsc::channel();
        server
            .0
            .send((sample(&root).expect("sample project"), tx))
            .expect("server worker");
        rx.recv().expect("server reply").expect("server startup");
        loop {
            std::thread::park();
        }
    }
    // Kalq fetches nothing by itself, so it says what is missing instead of loading it.
    #[cfg(windows)]
    if tauri::webview_version().is_err() {
        rfd::MessageDialog::new()
            .set_title("Kalq")
            .set_level(rfd::MessageLevel::Warning)
            .set_description(
                "Kalq needs a part of Windows called Microsoft Edge WebView2 Runtime, and this computer doesn't have it. Windows 11 normally does.\n\nKalq doesn't download it for you. It is free on Microsoft's own site: search for \"WebView2 Runtime\" at microsoft.com. Then start Kalq again.",
            )
            .show();
        std::process::exit(1);
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let config_dir = storage_dir(app.handle(), true)?;
            std::fs::create_dir_all(&config_dir)?;
            let config = config_dir.join("recent-projects.json");
            let recent: Vec<PathBuf> = std::fs::read(&config)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default();
            let last = recent
                .iter()
                .find(|p| p.join("project.yaml").is_file())
                .cloned();
            app.manage(Mutex::new(Projects { recent, config }));
            app.manage(worker());
            let path = match last {
                Some(p) => p,
                None => sample(&storage_dir(app.handle(), false)?)?,
            };
            if let Err(error) = open(app.handle(), path) {
                if error
                    .downcast_ref::<kalq_server::SourceError>()
                    .is_some_and(|e| matches!(e, kalq_server::SourceError::DatabaseUnavailable))
                {
                    // Refusal occurs before a window exists; terminate after showing the error.
                    report(app.handle(), error);
                    app.handle().exit(0);
                } else {
                    // A damaged last project must not keep Kalq from starting.
                    let example = sample(&storage_dir(app.handle(), false)?)?;
                    open(app.handle(), example)?;
                    report(app.handle(), error);
                }
            }
            Ok(())
        })
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            match id {
                "quit" => app.exit(0),
                "reload" => {
                    if let Some(w) = current_window(app) {
                        let _ = w.reload();
                    }
                }
                #[cfg(debug_assertions)]
                "devtools" => {
                    if let Some(w) = current_window(app) {
                        if w.is_devtools_open() {
                            w.close_devtools();
                        } else {
                            w.open_devtools();
                        }
                    }
                }
                "about" => app
                    .dialog()
                    .message(format!(
                        "{}\nVersion {}\nLicence: Apache-2.0",
                        app.config().product_name.as_deref().unwrap_or_default(),
                        app.package_info().version
                    ))
                    .show(|_| {}),
                "link" => {
                    let app = app.clone();
                    app.clone()
                        .dialog()
                        .file()
                        .set_title("Link a data file (used in place, not copied)")
                        .add_filter(
                            "Data",
                            &[
                                "csv", "tsv", "txt", "parquet", "json", "ndjson", "jsonl", "xlsx",
                                "arrow", "feather",
                            ],
                        )
                        .pick_file(move |selected| {
                            let Some(selected) = selected else { return };
                            // Import off the main thread: a first snapshot of a huge file takes a while.
                            let _ = std::thread::Builder::new()
                                .stack_size(kalq_engine::MAIN_STACK_BYTES)
                                .spawn(move || {
                                    let result =
                                        (|| -> Result<PathBuf, Box<dyn std::error::Error>> {
                                            let file = selected
                                                .into_path()
                                                .map_err(std::io::Error::other)?;
                                            let project = current_project(&app).ok_or(
                                                "Open a project before linking a data file.",
                                            )?;
                                            link_file(&project, &file)?;
                                            Ok(project)
                                        })()
                                        .map_err(|e| e.to_string());
                                    let handle = app.clone();
                                    let _ = app.run_on_main_thread(move || match result {
                                        // Reopen so the running server picks up the new table.
                                        Ok(project) => {
                                            if let Err(e) = open(&handle, project) {
                                                report(&handle, e);
                                            }
                                        }
                                        Err(e) => report(&handle, e),
                                    });
                                });
                        });
                }
                "open" | "new" => {
                    let app = app.clone();
                    let create = id == "new";
                    app.clone()
                        .dialog()
                        .file()
                        .set_title(if create {
                            "Choose an empty folder for the new project"
                        } else {
                            "Open project folder"
                        })
                        .pick_folder(move |selected| {
                            if let Some(selected) = selected {
                                let result = (|| -> Result<(), Box<dyn std::error::Error>> {
                                    let path =
                                        selected.into_path().map_err(std::io::Error::other)?;
                                    let path = if create {
                                        kalq_cli::ops::init(&path, None)?;
                                        path
                                    } else {
                                        project_root(&path).map_err(std::io::Error::other)?
                                    };
                                    let handle = app.clone();
                                    app.run_on_main_thread(move || {
                                        if let Err(e) = open(&handle, path) {
                                            report(&handle, e);
                                        }
                                    })?;
                                    Ok(())
                                })();
                                if let Err(e) = result {
                                    report(&app, e);
                                }
                            }
                        });
                }
                _ => {
                    if let Some(index) = id
                        .strip_prefix("recent:")
                        .and_then(|s| s.parse::<usize>().ok())
                    {
                        let path = app
                            .state::<Mutex<Projects>>()
                            .lock()
                            .unwrap()
                            .recent
                            .get(index)
                            .cloned();
                        if let Some(path) = path {
                            if let Err(e) = open(app, path) {
                                report(app, e);
                            }
                        }
                    }
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("desktop application failed");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recent_is_unique_and_bounded() {
        let mut paths = Vec::new();
        for i in 0..12 {
            remember(&mut paths, PathBuf::from(i.to_string()));
        }
        remember(&mut paths, PathBuf::from("5"));
        assert_eq!(paths.len(), 10);
        assert_eq!(paths[0], PathBuf::from("5"));
        assert_eq!(paths.iter().filter(|p| p.as_os_str() == "5").count(), 1);
    }
    #[test]
    fn link_file_registers_in_place_without_copying() {
        let dir = tempfile::tempdir().unwrap();
        let project = sample(dir.path()).unwrap();
        let outside = tempfile::tempdir().unwrap();
        let big = outside.path().join("events.csv");
        std::fs::write(&big, "id,kind\n1,a\n2,b\n").unwrap();
        link_file(&project, &big).unwrap();
        let ctx = kalq_cli::ops::Ctx::open(&project, &kalq_engine::EngineConfig::default(), false)
            .unwrap();
        let table = ctx
            .project
            .tables
            .iter()
            .find(|t| t.name == "events")
            .expect("linked table registered");
        assert_eq!(
            std::path::Path::new(table.source.path.as_deref().unwrap()),
            kalq_engine::paths::canonical(&big).unwrap()
        );
        assert!(
            !project.join("data/events.csv").exists(),
            "linked file must not be copied"
        );
    }

    #[test]
    fn project_root_finds_nested_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        // Not a project, no children: friendly error.
        assert!(project_root(root)
            .unwrap_err()
            .contains("isn't a Kalq project"));
        // Example layout: <example>/kalq-project/project.yaml.
        let nested = root.join("kalq-project");
        std::fs::create_dir(&nested).unwrap();
        std::fs::write(nested.join("project.yaml"), "name: x\n").unwrap();
        std::fs::create_dir(root.join("data")).unwrap();
        assert_eq!(project_root(root).unwrap(), nested);
        // The project folder itself resolves to itself.
        assert_eq!(project_root(&nested).unwrap(), nested);
        // Several unnamed child projects: ask the user to pick one.
        let other = tempfile::tempdir().unwrap();
        for n in ["a", "b"] {
            std::fs::create_dir(other.path().join(n)).unwrap();
            std::fs::write(other.path().join(n).join("project.yaml"), "name: x\n").unwrap();
        }
        assert!(project_root(other.path()).unwrap_err().contains("several"));
        std::fs::remove_dir_all(other.path().join("b")).unwrap();
        assert_eq!(project_root(other.path()).unwrap(), other.path().join("a"));
    }

    #[test]
    fn failed_switch_keeps_current_server_running() {
        let dir = tempfile::tempdir().unwrap();
        let project = sample(dir.path()).unwrap();
        let server = worker();
        let (tx, rx) = mpsc::channel();
        server.0.send((project, tx)).unwrap();
        let url: tauri::Url = rx.recv().unwrap().unwrap().parse().unwrap();
        let (tx, rx) = mpsc::channel();
        server.0.send((dir.path().join("missing"), tx)).unwrap();
        assert!(rx.recv().unwrap().is_err());
        assert!(std::net::TcpStream::connect(("127.0.0.1", url.port().unwrap())).is_ok());
    }

    #[test]
    fn sample_contains_sales_and_preserves_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = sample(dir.path()).unwrap();
        let ctx =
            kalq_cli::ops::Ctx::open(&path, &kalq_engine::EngineConfig::default(), false).unwrap();
        assert!(ctx.engine.tables().iter().any(|t| t.name == "Sales"));
        let columns = ctx.engine.table_columns(None, "Sales").unwrap();
        assert!(columns.iter().any(|c| c.0 == "Money Amount"));
        assert!(columns.iter().any(|c| c.0 == "Category 1"));
        drop(ctx);
        std::fs::write(path.join("sales.csv"), "edited").unwrap();
        assert_eq!(sample(dir.path()).unwrap(), path);
        assert_eq!(
            std::fs::read_to_string(path.join("sales.csv")).unwrap(),
            "edited"
        );
    }
}
