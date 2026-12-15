use crate::model::{Canvas, CanvasEntry, Project};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Workspace directory: `$ATLAS_DIR`, or first CLI argument, or the OS app-data dir.
pub fn workspace_dir() -> PathBuf {
    if let Ok(d) = std::env::var("ATLAS_DIR") {
        if !d.trim().is_empty() {
            return PathBuf::from(d);
        }
    }
    if let Some(arg) = std::env::args().nth(1) {
        if !arg.starts_with('-') {
            return PathBuf::from(arg);
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            if !appdata.trim().is_empty() {
                return Path::new(&appdata).join("Atlas");
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            if !xdg.trim().is_empty() {
                return Path::new(&xdg).join("atlas");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            if !home.trim().is_empty() {
                return Path::new(&home).join(".local/share/atlas");
            }
        }
    }
    PathBuf::from("atlas-data")
}

pub fn canvases_root(workspace: &Path) -> PathBuf {
    workspace.join("canvases")
}

pub fn canvas_dir(workspace: &Path, dir: &str) -> PathBuf {
    canvases_root(workspace).join(dir)
}

pub fn canvas_assets_dir(workspace: &Path, dir: &str) -> PathBuf {
    canvas_dir(workspace, dir).join("assets")
}

fn write_atomic(path: &Path, contents: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, contents)?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

pub fn save_project(workspace: &Path, project: &Project) -> std::io::Result<()> {
    let _ = std::fs::create_dir_all(workspace);
    let json = serde_json::to_string_pretty(project)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
    write_atomic(&workspace.join("project.json"), &json)
}

pub fn load_canvas(workspace: &Path, dir: &str) -> Canvas {
    let path = canvas_dir(workspace, dir).join("canvas.json");
    match std::fs::read_to_string(&path) {
        Ok(text) => match serde_json::from_str::<Canvas>(&text) {
            Ok(canvas) => canvas,
            Err(err) => {
                eprintln!("atlas: could not parse {}: {err}", path.display());
                Canvas::empty()
            }
        },
        Err(_) => Canvas::empty(),
    }
}

pub fn save_canvas(workspace: &Path, dir: &str, canvas: &Canvas) -> std::io::Result<()> {
    let cdir = canvas_dir(workspace, dir);
    std::fs::create_dir_all(cdir.join("assets"))?;
    let json = serde_json::to_string_pretty(canvas)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
    write_atomic(&cdir.join("canvas.json"), &json)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = true;
    for ch in name.chars() {
        let c = ch.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            out.push(c);
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "canvas".to_string()
    } else {
        trimmed
    }
}

fn unique_dir(workspace: &Path, entries: &[CanvasEntry], base: &str) -> String {
    let mut candidate = base.to_string();
    let mut n = 2u32;
    loop {
        let taken = entries.iter().any(|e| e.dir == candidate)
            || canvas_dir(workspace, &candidate).exists();
        if !taken {
            return candidate;
        }
        candidate = format!("{base}-{n}");
        n += 1;
    }
}

/// Case-insensitive unique name; returns `base` if free, otherwise `base 2`, `base 3`, …
pub fn unique_canvas_name(project: &Project, base: &str) -> String {
    let base = base.trim();
    let base = if base.is_empty() {
        "Untitled canvas"
    } else {
        base
    };
    if !name_taken(project, base, None) {
        return base.to_string();
    }
    let mut n = 2u32;
    loop {
        let candidate = format!("{base} {n}");
        if !name_taken(project, &candidate, None) {
            return candidate;
        }
        n += 1;
    }
}

pub fn name_taken(project: &Project, name: &str, except_id: Option<u64>) -> bool {
    let lower = name.to_lowercase();
    project.canvases.iter().any(|c| {
        Some(c.id) != except_id
            && (c.name.to_lowercase() == lower
                || c.aliases.iter().any(|a| a.to_lowercase() == lower))
    })
}

/// Creates a canvas folder and entry on disk. Does not add it to the project.
pub fn create_canvas_entry(
    workspace: &Path,
    project: &mut Project,
    base_name: &str,
    canvas: &Canvas,
) -> std::io::Result<CanvasEntry> {
    let name = unique_canvas_name(project, base_name);
    let dir = unique_dir(workspace, &project.canvases, &slugify(&name));
    let id = project.next_canvas_id.max(1);
    let entry = CanvasEntry {
        id,
        name,
        dir,
        aliases: Vec::new(),
    };
    save_canvas(workspace, &entry.dir, canvas)?;
    project.next_canvas_id = id + 1;
    Ok(entry)
}

/// Moves a canvas folder to `<workspace>/.trash/<dir>-<unix-secs>` so deletes are recoverable.
pub fn move_canvas_to_trash(workspace: &Path, entry: &CanvasEntry) -> std::io::Result<()> {
    let trash = workspace.join(".trash");
    std::fs::create_dir_all(&trash)?;
    let mut target = trash.join(format!("{}-{}", entry.dir, now_secs()));
    let mut n = 2u32;
    while target.exists() {
        target = trash.join(format!("{}-{}-{n}", entry.dir, now_secs()));
        n += 1;
    }
    std::fs::rename(canvas_dir(workspace, &entry.dir), target)
}

fn move_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    if let Ok(()) = std::fs::rename(src, dst) {
        return Ok(());
    }
    copy_dir_recursive(src, dst)?;
    std::fs::remove_dir_all(src)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let path = entry.path();
        let target = dst.join(entry.file_name());
        if path.is_dir() {
            copy_dir_recursive(&path, &target)?;
        } else {
            std::fs::copy(&path, &target)?;
        }
    }
    Ok(())
}

/// Loads `project.json`, migrating a legacy single-canvas workspace (`canvas.json` +
/// `assets/` at the workspace root) on first run, or creating a fresh project.
pub fn load_project(workspace: &Path) -> Project {
    let _ = std::fs::create_dir_all(workspace);
    let _ = std::fs::create_dir_all(canvases_root(workspace));
    let proj_path = workspace.join("project.json");
    if proj_path.exists() {
        match std::fs::read_to_string(&proj_path)
            .map_err(|e| e.to_string())
            .and_then(|text| serde_json::from_str::<Project>(&text).map_err(|e| e.to_string()))
        {
            Ok(mut project) => {
                if project.canvases.is_empty() {
                    if let Ok(entry) =
                        create_canvas_entry(workspace, &mut project, "Canvas 1", &Canvas::default())
                    {
                        project.active = entry.id;
                        project.canvases.push(entry);
                        let _ = save_project(workspace, &project);
                    }
                }
                if project.active_entry().is_none() {
                    project.active = project.canvases.first().map_or(1, |c| c.id);
                    let _ = save_project(workspace, &project);
                }
                return project;
            }
            Err(err) => {
                eprintln!("atlas: could not parse {}: {err}", proj_path.display());
                let backup = workspace.join(format!("project.json.bak-{}", now_secs()));
                let _ = std::fs::rename(&proj_path, backup);
            }
        }
    }

    let legacy_canvas = workspace.join("canvas.json");
    let legacy_assets = workspace.join("assets");
    let mut project = Project {
        version: 1,
        canvases: Vec::new(),
        active: 1,
        next_canvas_id: 1,
        accent: crate::model::default_accent(),
    };

    if legacy_canvas.exists() {
        let dir = unique_dir(workspace, &project.canvases, "main");
        let cdir = canvas_dir(workspace, &dir);
        let _ = std::fs::create_dir_all(&cdir);
        if legacy_assets.exists() {
            let _ = move_dir(&legacy_assets, &cdir.join("assets"));
        }
        let _ = std::fs::create_dir_all(cdir.join("assets"));
        if let Err(e) = std::fs::rename(&legacy_canvas, cdir.join("canvas.json")) {
            eprintln!("atlas: could not migrate canvas.json: {e}");
        }
        let entry = CanvasEntry {
            id: 1,
            name: "Canvas 1".to_string(),
            dir,
            aliases: Vec::new(),
        };
        project.next_canvas_id = 2;
        project.active = 1;
        project.canvases.push(entry);
    } else {
        let mut seed = Canvas::default();
        seed.z_locked = false;
        match create_canvas_entry(workspace, &mut project, "Canvas 1", &seed) {
            Ok(entry) => {
                project.active = entry.id;
                project.canvases.push(entry);
            }
            Err(e) => {
                eprintln!("atlas: could not create first canvas: {e}");
                project.canvases.push(CanvasEntry {
                    id: 1,
                    name: "Canvas 1".to_string(),
                    dir: "canvas-1".to_string(),
                    aliases: Vec::new(),
                });
                project.active = 1;
                project.next_canvas_id = 2;
            }
        }
    }
    if let Err(e) = save_project(workspace, &project) {
        eprintln!("atlas: could not write project.json: {e}");
    }
    project
}

/// Creates a new canvas on disk and registers it in the project (does not switch to it).
pub fn add_canvas(
    workspace: &Path,
    project: &mut Project,
    base_name: &str,
    canvas: &Canvas,
) -> std::io::Result<CanvasEntry> {
    let entry = create_canvas_entry(workspace, project, base_name, canvas)?;
    project.canvases.push(entry.clone());
    save_project(workspace, project)?;
    Ok(entry)
}
