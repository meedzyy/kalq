#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc, Mutex, RwLock,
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

/// The project as the running server holds it; every change goes through this one copy.
type Shared = Arc<RwLock<kalq_cli::ops::Ctx>>;
type Reply = mpsc::Sender<Result<(String, Shared), String>>;
/// A file is being linked; the project must not be opened a second time until that is done.
static LINKING: AtomicBool = AtomicBool::new(false);
const BUSY: &str = "Kalq is still adding your file. Please try again when its table is there.";
/// What the server thread is asked to do. A new project's server runs beside the old one until
/// its window is there (`Settle(true)`) or could not be made (`Settle(false)`).
enum Ask {
    Open(PathBuf, Reply),
    Settle(bool),
}
struct Server(mpsc::Sender<Ask>);
struct Projects {
    recent: Vec<PathBuf>,
    config: PathBuf,
    /// The project in the window, with its folder.
    shared: Option<Shared>,
    folder: Option<PathBuf>,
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

/// Register `file` as a table without copying it (large files stay where they are). `project` is
/// the copy the server itself works on, so that nothing saved in the window meanwhile is lost.
fn link_file(project: &Shared, file: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut ctx = project
        .write()
        .map_err(|_| "The project is no longer available. Close Kalq and start it again.")?;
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
    let (tx, rx) = mpsc::channel::<Ask>();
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
            let mut waiting: Option<tokio::task::JoinHandle<()>> = None;
            for ask in rx {
                let (path, reply) = match ask {
                    Ask::Open(path, reply) => (path, reply),
                    Ask::Settle(keep) => {
                        let done = if keep && waiting.is_some() {
                            std::mem::replace(&mut active, waiting.take())
                        } else {
                            waiting.take()
                        };
                        if let Some(done) = done {
                            done.abort();
                        }
                        continue;
                    }
                };
                let result = runtime
                    .block_on(kalq_server::start_shared(&path, 0))
                    .map(|(addr, token, task, shared)| {
                        if let Some(old) = waiting.replace(task) {
                            old.abort();
                        }
                        let url = format!("http://{addr}/?token={token}");
                        println!("{url}");
                        (url, shared)
                    })
                    .map_err(|e| e.to_string());
                let _ = reply.send(result);
            }
            for task in [active, waiting].into_iter().flatten() {
                task.abort();
            }
        })
        .expect("server thread");
    Server(tx)
}

/// The example project in `dir`; made if there is none that can be opened. The work (a first
/// import) runs on a thread of its own with 8 MiB: Windows gives the window's thread only 1 MiB.
fn sample(dir: &Path) -> Result<PathBuf, Box<dyn std::error::Error>> {
    example(dir, false)
}

/// Like [`sample`]; with `fresh` always a new one, whatever is there already.
fn example(dir: &Path, fresh: bool) -> Result<PathBuf, Box<dyn std::error::Error>> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(kalq_engine::MAIN_STACK_BYTES)
            .spawn_scoped(scope, || make_sample(dir, fresh).map_err(|e| e.to_string()))?
            .join()
            .map_err(|_| "the sample project could not be made".to_string())?
            .map_err(Into::into)
    })
}

fn make_sample(dir: &Path, fresh: bool) -> Result<PathBuf, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    for n in 1..1000 {
        let path = dir.join(match n {
            1 => "Getting Started".to_string(),
            n => format!("Getting Started {n}"),
        });
        // Only into a folder that is new: whatever is there already belongs to the person.
        match std::fs::create_dir(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if !fresh && kalq_server::SourceProject::load(&path).is_ok() {
                    return Ok(path);
                }
                continue;
            }
            Err(e) => return Err(e.into()),
        }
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
        return Ok(path);
    }
    Err("there is no room for another example project".into())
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
    if LINKING.load(Ordering::SeqCst) {
        return Err(BUSY.into());
    }
    let path = kalq_engine::paths::canonical(&path)?;
    // Already in the window: only bring it forward, so that nothing typed there is lost. Two servers on one project would undo each other.
    if app
        .state::<Mutex<Projects>>()
        .lock()
        .unwrap()
        .folder
        .as_ref()
        == Some(&path)
    {
        if let Some(w) = current_window(app) {
            let _ = w.unminimize();
            let _ = w.set_focus();
            return Ok(());
        }
    }
    // Preserve the typed project error before the worker serialises errors for its channel.
    kalq_server::SourceProject::load(&path)?;
    let (tx, rx) = mpsc::channel();
    app.state::<Server>().0.send(Ask::Open(path.clone(), tx))?;
    let (url, shared) = rx.recv()?.map_err(std::io::Error::other)?;
    let url: tauri::Url = url.parse()?;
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
    let built = builder.build();
    app.state::<Server>().0.send(Ask::Settle(built.is_ok()))?;
    built?;
    // The project is open: whatever fails from here on must not be told as "could not open".
    for w in old {
        let _ = w.destroy();
    }
    {
        let state = app.state::<Mutex<Projects>>();
        let mut state = state.lock().unwrap();
        state.shared = Some(shared);
        state.folder = Some(path.clone());
        remember(&mut state.recent, path);
        let list = serde_json::to_vec_pretty(&state.recent)?;
        if let Err(e) = std::fs::write(&state.config, list) {
            eprintln!("the list of recent projects was not saved: {e}");
        }
    }
    if let Err(e) = menu(app) {
        eprintln!("the menu was not renewed: {e}");
    }
    Ok(())
}

fn report(app: &tauri::AppHandle, error: impl std::fmt::Display) {
    app.dialog()
        .message(error.to_string())
        .title("Project error")
        .show(|_| {});
}

/// Projects live in the person's own folder (`Kalq`), never in the app's data folder: the Windows
/// uninstaller offers to delete that one. Debug smoke launches stay in a folder of their own.
fn storage_dir(app: &tauri::AppHandle, config: bool) -> tauri::Result<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(root) = std::env::var_os("KALQ_DESKTOP_TEST_DIR") {
        return Ok(PathBuf::from(root).join(if config { "config" } else { "data" }));
    }
    if config {
        app.path().app_config_dir()
    } else {
        Ok(app.path().home_dir()?.join("Kalq"))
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
            .send(Ask::Open(sample(&root).expect("sample project"), tx))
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
                "Kalq needs a part of Windows called Microsoft Edge WebView2 Runtime, but couldn't find it. Windows 11 normally has it.\n\nKalq doesn't download it for you. It is free on Microsoft's own site: search for \"WebView2 Runtime\" at microsoft.com. Then start Kalq again.",
            )
            .show();
        std::process::exit(1);
    }
    tauri::Builder::default()
        // Two copies would each keep the project in memory and undo each other's changes, so a
        // second start only brings the first window forward.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(w) = current_window(app) {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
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
            let missing = recent
                .first()
                .filter(|first| last.as_ref() != Some(first))
                .map(|first| {
                    format!(
                        "Kalq can't find your last project any more:\n{}\n\nIf you moved it, use File → Open Project Folder… to open it from its new place.",
                        first.display()
                    )
                });
            app.manage(Mutex::new(Projects {
                recent,
                config,
                shared: None,
                folder: None,
            }));
            app.manage(worker());
            let path = match last {
                Some(p) => p,
                None => sample(&storage_dir(app.handle(), false)?)?,
            };
            if let Err(error) = open(app.handle(), path.clone()) {
                if error
                    .downcast_ref::<kalq_server::SourceError>()
                    .is_some_and(|e| matches!(e, kalq_server::SourceError::DatabaseUnavailable))
                {
                    // Refusal occurs before a window exists; terminate after showing the error.
                    report(app.handle(), error);
                    app.handle().exit(0);
                } else {
                    // A damaged last project must not keep Kalq from starting.
                    let made =
                        example(&storage_dir(app.handle(), false)?, true)?;
                    open(app.handle(), made)?;
                    report(
                        app.handle(),
                        format!(
                            "Kalq could not open {}:\n{error}\n\nYou see a new example project instead. Your own is still in its folder.",
                            path.display()
                        ),
                    );
                }
            } else if let Some(missing) = missing {
                report(app.handle(), missing);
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
                            let project =
                                app.state::<Mutex<Projects>>().lock().unwrap().shared.clone();
                            let Some(project) = project else {
                                return report(&app, "Open a project before linking a data file.");
                            };
                            if LINKING.swap(true, Ordering::SeqCst) {
                                return report(&app, BUSY);
                            }
                            // Import off the main thread: a first snapshot of a huge file takes a while.
                            let spawned = std::thread::Builder::new()
                                .stack_size(kalq_engine::MAIN_STACK_BYTES)
                                .spawn(move || {
                                    let result = selected
                                        .into_path()
                                        .map_err(|e| e.to_string())
                                        .and_then(|file| {
                                            link_file(&project, &file).map_err(|e| e.to_string())
                                        });
                                    LINKING.store(false, Ordering::SeqCst);
                                    match result {
                                        // The page asks its server for the tables again. No reload: something
                                        // typed but not yet saved stays.
                                        Ok(()) => {
                                            if let Some(w) = current_window(&app) {
                                                let _ = w.eval(
                                                    "window.dispatchEvent(new Event('kalq-tables-changed'))",
                                                );
                                            }
                                        }
                                        Err(e) => report(&app, e),
                                    }
                                });
                            if spawned.is_err() {
                                LINKING.store(false, Ordering::SeqCst);
                            }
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
        let server = worker();
        let (tx, rx) = mpsc::channel();
        server.0.send(Ask::Open(project.clone(), tx)).unwrap();
        let (_, shared) = rx.recv().unwrap().unwrap();
        // Something the page saves before and after must survive the link.
        let note = |text: &str| {
            let mut ctx = shared.write().unwrap();
            ctx.project.name.push_str(text);
            ctx.project.save().unwrap();
        };
        note(" one");
        link_file(&shared, &big).unwrap();
        note(" two");
        drop(shared);
        let ctx = kalq_cli::ops::Ctx::open(&project, &kalq_engine::EngineConfig::default(), false)
            .unwrap();
        let table = ctx
            .project
            .tables
            .iter()
            .find(|t| t.name == "events")
            .expect("linked table registered");
        assert!(
            ctx.project.name.ends_with(" one two"),
            "{}",
            ctx.project.name
        );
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
        server.0.send(Ask::Open(project, tx)).unwrap();
        let url: tauri::Url = rx.recv().unwrap().unwrap().0.parse().unwrap();
        let (tx, rx) = mpsc::channel();
        server
            .0
            .send(Ask::Open(dir.path().join("missing"), tx))
            .unwrap();
        assert!(rx.recv().unwrap().is_err());
        let up = |url: &tauri::Url| {
            std::net::TcpStream::connect(("127.0.0.1", url.port().unwrap())).is_ok()
        };
        assert!(up(&url));
        // A window that could not be made: the new server goes, the old one stays.
        server.0.send(Ask::Settle(true)).unwrap();
        let (tx, rx) = mpsc::channel();
        let other = sample(&dir.path().join("other")).unwrap();
        server.0.send(Ask::Open(other, tx)).unwrap();
        let second: tauri::Url = rx.recv().unwrap().unwrap().0.parse().unwrap();
        assert!(up(&url) && up(&second));
        server.0.send(Ask::Settle(false)).unwrap();
        for _ in 0..100 {
            if !up(&second) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(up(&url) && !up(&second));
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

    #[test]
    fn a_broken_or_half_empty_example_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let first = sample(dir.path()).unwrap();
        std::fs::write(first.join("project.yaml"), "name: [broken").unwrap();
        let second = sample(dir.path()).unwrap();
        assert_ne!(first, second);
        assert_eq!(
            std::fs::read_to_string(first.join("project.yaml")).unwrap(),
            "name: [broken"
        );
        std::fs::remove_file(second.join("project.yaml")).unwrap();
        std::fs::write(second.join("sales.csv"), "mine").unwrap();
        let third = sample(dir.path()).unwrap();
        assert!(third != first && third != second);
        assert_eq!(
            std::fs::read_to_string(second.join("sales.csv")).unwrap(),
            "mine"
        );
        assert_ne!(example(dir.path(), true).unwrap(), third);
    }
}
