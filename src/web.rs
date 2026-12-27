//! The web app: a small JSON API plus the UI, which is built into the binary.

use crate::config::Config;
use crate::{auth, briefs, index, organize, skills};
use axum::{
    body::Body,
    extract::{Query, Request, State},
    http::{header, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
    Json, Router,
};
use rusqlite::{params, Connection};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

#[derive(rust_embed::RustEmbed)]
#[folder = "ui/"]
struct Ui;

pub struct App {
    pub cfg: Config,
    /// Used for every API read.
    pub db: Mutex<Connection>,
    /// The indexer opens its own connection here, so a long index never blocks the API.
    pub db_path: std::path::PathBuf,
    pub indexing: AtomicBool,
    /// organize.toml, re-read when it changes on disk.
    pub org: RwLock<OrgState>,
    /// Approve / send / stop for running agents, fed by Claude Code's hooks.
    pub control: crate::control::Control,
    /// Live agents, pushed to the web app as they change.
    pub pulse: crate::pulse::Pulse,
    /// Agents Arqab started itself, and the watchdog over them.
    pub swarm: crate::swarm::Swarm,
    /// What the brain's recall reads.
    pub recall: crate::memory::Recall,
}

impl App {
    /// The index. A panic elsewhere while it was held does not lock everyone out:
    /// an unfinished transaction has already been rolled back.
    pub(crate) fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A connection of its own, for reads that also wait on something slow such as git.
    pub(crate) fn own_conn(&self) -> anyhow::Result<Connection> {
        Ok(Connection::open_with_flags(&self.db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)?)
    }
}

pub(crate) type Shared = Arc<App>;

pub fn router(app: Shared) -> Router {
    let (gate, sign_in) = sign_in_routes(&app);
    let api = Router::new()
        .route("/summary", get(summary))
        .route("/projects", get(projects))
        .route("/sessions", get(sessions))
        .route("/session", get(session))
        .route("/search", get(search))
        .route("/organize", get(get_organize))
        .route("/categories", post(post_categories))
        .route("/project", post(post_project))
        .route("/projects/bulk", post(post_bulk))
        .route("/chat", post(post_chat))
        .route("/briefs", get(list_briefs))
        .route("/brain", get(brain))
        .route("/live", get(live_agents))
        .route("/control", get(control_state))
        .route("/control/decide", post(control_decide))
        .route("/control/send", post(control_send))
        .route("/control/stop", post(control_stop))
        .route("/control/away", post(control_away))
        .route("/control/hooks", post(control_hooks))
        .route("/brief", get(get_brief).post(post_brief))
        .route("/brief/prompt", get(brief_prompt))
        .route("/brief/context", get(brief_context))
        .route("/reviews", get(list_reviews))
        .route("/review", get(get_review).post(post_review))
        .route("/review/prompt", get(review_prompt))
        .route("/review/context", get(review_context))
        .route("/skills", post(skills_create))
        .route("/skills/sync", post(skills_sync))
        .route("/reindex", post(reindex))
        .merge(crate::pulse::routes())
        .merge(crate::answers::routes())
        .merge(crate::swarm::routes())
        .merge(crate::memory::routes())
        .merge(crate::money::routes())
        .merge(crate::plan::routes())
        .merge(crate::skillwatch::routes(&app))
        .merge(crate::jarvis::routes(&app.cfg))
        .layer(axum::extract::DefaultBodyLimit::max(1 << 20))
        .layer(middleware::from_fn(hide_secrets))
        .layer(middleware::from_fn(own_page_only))
        .layer(middleware::from_fn_with_state(gate, auth::require));
    // Claude Code's hooks, through `arqab hook`: this computer only, with the token.
    let hooks = Router::new().route("/hook/{kind}", post(hook)).layer(axum::extract::DefaultBodyLimit::max(1 << 20));
    Router::new()
        .nest("/api", api)
        .merge(hooks)
        .merge(sign_in)
        .fallback(get(static_file))
        .with_state(app)
}

/// Old chats hold real keys and passwords. None of them leaves in an answer, whichever endpoint it is.
/// Left alone: files you edit in the app, because saving a masked copy would overwrite the real text.
async fn hide_secrets(req: Request, next: Next) -> Response {
    let edited = matches!(req.uri().path(), "/brief" | "/review" | "/organize" | "/categories") || req.uri().path().starts_with("/money");
    let res = next.run(req).await;
    let json = res.headers().get(header::CONTENT_TYPE).is_some_and(|v| v.as_bytes().starts_with(b"application/json"));
    if edited || !json {
        return res;
    }
    let (mut parts, body) = res.into_parts();
    let masked = async {
        let bytes = axum::body::to_bytes(body, usize::MAX).await.map_err(fail)?;
        blocking(move || {
            let mut v: Value = serde_json::from_slice(&bytes)?;
            crate::memory::mask_json(&mut v);
            Ok(serde_json::to_vec(&v)?)
        })
        .await
    };
    match masked.await {
        Ok(bytes) => {
            parts.headers.remove(header::CONTENT_LENGTH);
            Response::from_parts(parts, Body::from(bytes))
        }
        Err(e) => e.into_response(),
    }
}

/// Changes only come from Arqab's own page (or a script with the token). A page on another
/// port of this computer counts as the same site for cookies, so the cookie alone is not enough.
async fn own_page_only(req: Request, next: Next) -> Response {
    if req.method().is_safe() || from_own_page(req.headers()) {
        return next.run(req).await;
    }
    (StatusCode::FORBIDDEN, Json(json!({"error": "This request came from another page, so Arqab ignored it."}))).into_response()
}

fn from_own_page(h: &axum::http::HeaderMap) -> bool {
    let get = |k: &str| h.get(k).and_then(|v| v.to_str().ok());
    if let Some(site) = get("sec-fetch-site") {
        return site == "same-origin";
    }
    match get("origin") {
        // Behind a tunnel the name the browser used may arrive in X-Forwarded-Host.
        Some(o) => o.split_once("://").is_some_and(|(_, host)| [get("host"), get("x-forwarded-host")].contains(&Some(host))),
        None => true, // not a browser
    }
}

// ---------- auth ----------

// Everything about signing in lives in auth.rs: passkeys, sessions, and the token as
// the recovery key. This block only plugs it in.

fn sign_in_routes(app: &Shared) -> (auth::Gate, Router<Shared>) {
    let cfg = &app.cfg;
    let gate: auth::Gate = Arc::new(auth::Auth::open(&cfg.token, cfg.public_origin.as_deref(), cfg.port, &crate::config::data_dir()).other_devices(cfg.open_to_network));
    let front = gate.clone();
    // The front page sends you to /login until you are signed in.
    let home = move |State(app): State<Shared>, req: Request| {
        let gate = front.clone();
        async move {
            if auth::signed_in(&gate, &req) {
                static_file(State(app), req).await
            } else {
                Redirect::to("/login").into_response()
            }
        }
    };
    (gate.clone(), auth::routes(gate).route("/", get(home)))
}

// ---------- helpers ----------

pub(crate) type ApiResult = Result<Json<Value>, (StatusCode, Json<Value>)>;

pub(crate) fn fail(e: impl std::fmt::Display) -> (StatusCode, Json<Value>) {
    (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()})))
}

/// Runs a database read off the async threads.
pub(crate) async fn with_db<T: Send + 'static>(app: &Shared, f: impl FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static) -> Result<T, (StatusCode, Json<Value>)> {
    let app = app.clone();
    tokio::task::spawn_blocking(move || {
        let conn = app.conn();
        f(&conn).map_err(fail)
    })
    .await
    .map_err(fail)?
}

pub(crate) fn rows(stmt: &mut rusqlite::Statement, args: impl rusqlite::Params) -> rusqlite::Result<Vec<Value>> {
    let names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    let mut out = Vec::new();
    let mut q = stmt.query(args)?;
    while let Some(r) = q.next()? {
        let mut obj = serde_json::Map::new();
        for (i, n) in names.iter().enumerate() {
            let v = match r.get_ref(i)? {
                rusqlite::types::ValueRef::Null => Value::Null,
                rusqlite::types::ValueRef::Integer(n) => json!(n),
                rusqlite::types::ValueRef::Real(f) => json!(f),
                rusqlite::types::ValueRef::Text(t) => json!(String::from_utf8_lossy(t)),
                rusqlite::types::ValueRef::Blob(_) => Value::Null,
            };
            obj.insert(n.clone(), v);
        }
        out.push(Value::Object(obj));
    }
    Ok(out)
}

// ---------- API ----------

async fn summary(State(app): State<Shared>) -> ApiResult {
    let indexing = app.indexing.load(Ordering::Relaxed);
    let a = app.clone();
    let v = blocking(move || {
        let c = a.conn();
        let count = |sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0));
        let mut by_source = c.prepare_cached("SELECT source, COUNT(*) AS chats, MAX(updated_at) AS last FROM sessions WHERE parent_id IS NULL GROUP BY source")?;
        // `machine` is null for chats from this computer.
        let mut by_machine = c.prepare_cached("SELECT machine, COUNT(*) AS chats, MAX(updated_at) AS last FROM sessions WHERE parent_id IS NULL GROUP BY machine ORDER BY machine")?;
        let sources = rows(&mut by_source, [])?;
        let machines = rows(&mut by_machine, [])?;
        let sessions: i64 = machines.iter().filter_map(|m| m["chats"].as_i64()).sum();
        let projects = effective_projects(&a, &c)?;
        let visible = projects.iter().filter(|p| !p["hidden"].as_bool().unwrap_or(false));
        Ok(json!({
            "projects": visible.clone().count(),
            "sessions": sessions,
            "messages": count("SELECT COUNT(*) FROM messages")?,
            "dirty": projects.iter().filter(|p| p["dirty"].as_i64().unwrap_or(0) > 0).count(),
            "unsorted": visible.filter(|p| p["category"].is_null()).count(),
            "sources": sources,
            "machines": machines,
            "t3_url": a.cfg.t3_url,
            "library_dir": a.cfg.library_dir,
            "indexing": indexing,
            "version": env!("CARGO_PKG_VERSION"),
        }))
    })
    .await?;
    Ok(Json(v))
}

// ---------- organize.toml ----------

/// The organize file as last read, and why the file on disk could not be read, if it cannot.
pub struct OrgState {
    pub loaded: organize::Loaded,
    pub error: Option<String>,
}

impl App {
    pub fn new(cfg: Config, conn: Connection, db_path: std::path::PathBuf) -> App {
        let path = organize::file_in(&cfg.library_dir);
        let state = match organize::load(&path) {
            Ok(loaded) => OrgState { loaded, error: None },
            Err(e) => OrgState { loaded: organize::Loaded { organize: Default::default(), stamp: Default::default() }, error: Some(e.to_string()) },
        };
        App { cfg, db: Mutex::new(conn), db_path, indexing: AtomicBool::new(false), org: RwLock::new(state), control: Default::default(), pulse: Default::default(), swarm: Default::default(), recall: Default::default() }
    }

    fn org_path(&self) -> std::path::PathBuf {
        organize::file_in(&self.cfg.library_dir)
    }

    /// The current organize file. One stat per call; re-read only when it changed on disk.
    /// A file that cannot be read keeps the last good copy in use.
    pub fn organize(&self) -> (organize::Organize, Option<String>) {
        let path = self.org_path();
        {
            let st = self.org.read().unwrap_or_else(|e| e.into_inner());
            if st.loaded.stamp.is_current(&path) && st.error.is_none() {
                return (st.loaded.organize.clone(), None);
            }
        }
        let mut st = self.org.write().unwrap_or_else(|e| e.into_inner());
        if !st.loaded.stamp.is_current(&path) || st.error.is_some() {
            match organize::load(&path) {
                Ok(l) => {
                    st.loaded = l;
                    st.error = None;
                }
                Err(e) => st.error = Some(e.to_string()),
            }
        }
        (st.loaded.organize.clone(), st.error.clone())
    }

    /// Changes the organize file: `f` edits a copy, which is then saved. Nothing is written
    /// when `f` fails, the file cannot be read, or it changed under us.
    pub fn edit_organize<T>(&self, f: impl FnOnce(&mut organize::Organize) -> organize::Result<T>) -> organize::Result<T> {
        let path = self.org_path();
        let mut st = self.org.write().unwrap_or_else(|e| e.into_inner());
        if !st.loaded.stamp.is_current(&path) || st.error.is_some() {
            let l = organize::load(&path)?;
            st.loaded = l;
            st.error = None;
        }
        let mut org = st.loaded.organize.clone();
        let out = f(&mut org)?;
        let stamp = organize::save(&path, &org, &st.loaded.stamp)?;
        st.loaded = organize::Loaded { organize: org, stamp };
        Ok(out)
    }
}

fn org_fail(e: organize::Error) -> (StatusCode, Json<Value>) {
    let code = match &e {
        organize::Error::Invalid(_) => StatusCode::BAD_REQUEST,
        organize::Error::NotFound(_) => StatusCode::NOT_FOUND,
        organize::Error::Conflict(_) | organize::Error::Unparsable(_) | organize::Error::Changed => StatusCode::CONFLICT,
        organize::Error::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (code, Json(json!({"error": e.to_string()})))
}

pub(crate) fn bad(msg: impl std::fmt::Display) -> (StatusCode, Json<Value>) {
    (StatusCode::BAD_REQUEST, Json(json!({"error": msg.to_string()})))
}

fn not_found(msg: &str) -> (StatusCode, Json<Value>) {
    (StatusCode::NOT_FOUND, Json(json!({"error": msg})))
}

fn check_slug(slug: &str) -> Result<(), (StatusCode, Json<Value>)> {
    if briefs::valid_slug(slug) {
        Ok(())
    } else {
        Err(bad(format!("\"{slug}\" is not a project slug (lower-case letters, digits and -)")))
    }
}

// ---------- projects ----------

/// Every project as the UI sees it: the index's rows, with your choices from
/// organize.toml and the agent's suggestions from each brief laid over them.
/// Projects that exist only in organize.toml are listed too, with no chats.
pub(crate) fn effective_projects(app: &App, c: &Connection) -> anyhow::Result<Vec<Value>> {
    let (org, _) = app.organize();
    let now = briefs::now_unix();
    let briefs: HashMap<String, Arc<briefs::Doc>> =
        briefs::list_briefs(&app.cfg.library_dir).unwrap_or_default().into_iter().map(|d| (d.name.clone(), d)).collect();
    let mut stmt = c.prepare_cached(
        "SELECT p.path, p.name, p.is_git, p.branch, p.dirty, p.last_commit, p.last_commit_at, p.remote, p.found_by, p.slug, p.aliases,
                COUNT(s.id) AS chats, MAX(s.updated_at) AS last_chat_at, GROUP_CONCAT(DISTINCT s.source) AS agents,
                MAX(COALESCE(MAX(s.updated_at), 0), COALESCE(p.last_commit_at, 0)) AS active_at
         FROM projects p LEFT JOIN sessions s ON s.project_path = p.path AND s.parent_id IS NULL
         GROUP BY p.path ORDER BY active_at DESC",
    )?;
    let mut out = rows(&mut stmt, [])?;
    let mut seen = std::collections::HashSet::new();
    for row in &mut out {
        let aliases: Value = row["aliases"].as_str().and_then(|a| serde_json::from_str(a).ok()).unwrap_or(json!([]));
        row["aliases"] = json!(aliases
            .as_array()
            .map(|a| a.iter().map(|x| json!({"path": x["path"], "machine": x["machine"]})).collect::<Vec<_>>())
            .unwrap_or_default());
        let slug = row["slug"].as_str().map(str::to_owned).unwrap_or_else(|| briefs::slugify(row["name"].as_str().unwrap_or("")));
        row["slug"] = json!(slug);
        seen.insert(slug);
    }
    for (slug, entry) in &org.projects {
        if seen.contains(slug) {
            continue;
        }
        let path = entry.paths.first().cloned().unwrap_or_default();
        out.push(json!({
            "path": path, "name": slug, "is_git": 0, "branch": null, "dirty": 0, "last_commit": null, "last_commit_at": null,
            "remote": entry.remote, "found_by": "organize", "slug": slug, "aliases": [], "chats": 0, "last_chat_at": null,
            "agents": null, "active_at": 0,
        }));
    }
    for row in &mut out {
        let slug = row["slug"].as_str().unwrap_or("").to_owned();
        let entry = org.projects.get(&slug);
        let brief = briefs.get(&slug);
        if let Some(name) = entry.and_then(|e| e.name.clone()).or_else(|| brief.map(|b| b.title().to_owned()).filter(|t| *t != slug)) {
            row["name"] = json!(name);
        }
        let user_cat = entry.and_then(|e| e.category.clone()).filter(|c| org.has_category(c));
        let brief_cat = brief.and_then(|b| b.get("category")).filter(|c| org.has_category(c)).map(str::to_owned);
        let (category, cat_src) = match (user_cat, brief_cat) {
            (Some(c), _) => (Some(c), Some("user")),
            (None, Some(c)) => (Some(c), Some("brief")),
            _ => (None, None),
        };
        let user_status = entry.and_then(|e| e.status).map(|s| s.as_str());
        let brief_status = brief.and_then(|b| b.get("status")).filter(|s| briefs::STATUSES.contains(s));
        let (status, status_src) = match (user_status, brief_status) {
            (Some(s), _) => (Some(s.to_owned()), Some("user")),
            (None, Some(s)) => (Some(s.to_owned()), Some("brief")),
            _ => (None, None),
        };
        row["category"] = json!(category);
        row["category_source"] = json!(cat_src);
        row["status"] = json!(status);
        row["status_source"] = json!(status_src);
        row["pinned"] = json!(entry.is_some_and(|e| e.pinned));
        row["hidden"] = json!(entry.is_some_and(|e| e.hidden));
        row["brief"] = match brief {
            Some(b) => json!({"refreshed": b.get("refreshed"), "monetization": b.get("monetization"), "age_days": b.age_days(now)}),
            None => Value::Null,
        };
    }
    // Its own fold of the brain, the same on every page and for good.
    let areas: Vec<String> = org.categories.iter().map(|c| c.id.clone()).collect();
    crate::folds::mark(&app.cfg.library_dir, &areas, &mut out);
    Ok(out)
}

#[derive(Deserialize, Default)]
struct ProjectsQ {
    q: Option<String>,
    category: Option<String>,
    status: Option<String>,
    hidden: Option<String>,
}

fn filter_projects(all: Vec<Value>, q: &ProjectsQ) -> Vec<Value> {
    let text = q.q.as_deref().unwrap_or("").to_lowercase();
    let show_hidden = q.hidden.as_deref() == Some("1");
    all.into_iter()
        .filter(|p| {
            let s = |k: &str| p[k].as_str().unwrap_or("").to_lowercase();
            let cat = p["category"].as_str();
            (text.is_empty() || s("name").contains(&text) || s("path").contains(&text) || s("slug").contains(&text))
                && (show_hidden || !p["hidden"].as_bool().unwrap_or(false))
                && match q.category.as_deref() {
                    None | Some("") => true,
                    Some("none") => cat.is_none(),
                    Some(want) => cat.is_some_and(|c| c == want || c.strip_prefix(want).is_some_and(|r| r.starts_with('/'))),
                }
                && match q.status.as_deref() {
                    None | Some("") => true,
                    Some("none") => p["status"].is_null(),
                    Some(want) => p["status"].as_str() == Some(want),
                }
        })
        .collect()
}

async fn projects(State(app): State<Shared>, Query(q): Query<ProjectsQ>) -> ApiResult {
    let a = app.clone();
    let v = blocking(move || {
        let c = a.conn();
        Ok(filter_projects(effective_projects(&a, &c)?, &q))
    })
    .await?;
    Ok(Json(json!(v)))
}

/// Runs blocking work (the database, files) off the async threads.
pub(crate) async fn blocking<T: Send + 'static>(f: impl FnOnce() -> anyhow::Result<T> + Send + 'static) -> Result<T, (StatusCode, Json<Value>)> {
    tokio::task::spawn_blocking(f).await.map_err(fail)?.map_err(fail)
}

// ---------- organize endpoints ----------

fn organize_json(app: &App, projects: &[Value]) -> Value {
    let (org, error) = app.organize();
    let count = |id: &str| {
        projects
            .iter()
            .filter(|p| p["category"].as_str().is_some_and(|c| c == id || c.strip_prefix(id).is_some_and(|r| r.starts_with('/'))))
            .count()
    };
    let categories: Vec<Value> = org
        .categories
        .iter()
        .map(|c| {
            json!({"id": c.id, "name": c.name, "count": count(&c.id),
                   "children": c.children.iter().map(|k| json!({"id": k.id, "name": k.name, "count": count(&format!("{}/{}", c.id, k.id))})).collect::<Vec<_>>()})
        })
        .collect();
    let stamp = app.org.read().map(|s| s.loaded.stamp.mtime_secs()).unwrap_or(None);
    json!({
        "version": org.version, "file": app.org_path(), "mtime": stamp,
        "statuses": briefs::STATUSES, "categories": categories, "now_limit": app.cfg.now_limit, "error": error,
    })
}

async fn get_organize(State(app): State<Shared>) -> ApiResult {
    let a = app.clone();
    let v = blocking(move || {
        let c = a.conn();
        let projects = effective_projects(&a, &c)?;
        Ok(organize_json(&a, &projects))
    })
    .await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct CategoriesBody {
    categories: Vec<CategoryIn>,
}

#[derive(Deserialize)]
struct CategoryIn {
    #[serde(default)]
    id: Option<String>,
    name: String,
    #[serde(default)]
    children: Vec<CategoryIn>,
}

fn to_category(c: CategoryIn, depth: usize) -> Result<organize::Category, (StatusCode, Json<Value>)> {
    if depth > 1 && !c.children.is_empty() {
        return Err(bad("areas can only be two levels deep"));
    }
    Ok(organize::Category {
        id: c.id.unwrap_or_default(),
        name: c.name.trim().to_owned(),
        children: c.children.into_iter().map(|k| to_category(k, depth + 1)).collect::<Result<_, _>>()?,
    })
}

async fn post_categories(State(app): State<Shared>, Json(b): Json<CategoriesBody>) -> ApiResult {
    let tree: Vec<organize::Category> = b.categories.into_iter().map(|c| to_category(c, 1)).collect::<Result<_, _>>()?;
    let a = app.clone();
    let cleared = tokio::task::spawn_blocking(move || a.edit_organize(|o| o.set_categories(tree))).await.map_err(fail)?.map_err(org_fail)?;
    let mut v = get_organize(State(app)).await?.0;
    v["uncategorized"] = json!(cleared);
    Ok(Json(v))
}

#[derive(Deserialize)]
struct ProjectBody {
    slug: Option<String>,
    path: Option<String>,
    #[serde(default)]
    set: serde_json::Map<String, Value>,
    #[serde(default)]
    add_paths: Vec<String>,
    #[serde(default)]
    remove_paths: Vec<String>,
    rename_slug: Option<String>,
    merge_into: Option<String>,
}

/// The slug and folders of an indexed project, found by slug or by any of its folders.
fn indexed_project(c: &Connection, slug: Option<&str>, path: Option<&str>) -> rusqlite::Result<Option<(String, Vec<String>)>> {
    let mut stmt = c.prepare_cached("SELECT slug, path, aliases FROM projects")?;
    let all: Vec<(Option<String>, String, String)> = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.flatten().collect();
    let key = path.map(organize::alias_key);
    for (s, p, aliases) in all {
        let mut folders = vec![p];
        if let Ok(Value::Array(a)) = serde_json::from_str::<Value>(&aliases) {
            folders.extend(a.iter().filter_map(|x| x["path"].as_str().map(str::to_owned)));
        }
        let hit = match (slug, &key) {
            (Some(want), _) => s.as_deref() == Some(want),
            (None, Some(k)) => folders.iter().any(|f| organize::alias_key(f) == *k),
            _ => false,
        };
        if hit {
            let mut seen = std::collections::HashSet::new();
            folders.retain(|f| seen.insert(organize::alias_key(f)));
            return Ok(Some((s.unwrap_or_default(), folders)));
        }
    }
    Ok(None)
}

/// Applies one project's changes. Returns its slug afterwards and whether its folders changed.
fn apply_project(app: &App, b: ProjectBody) -> Result<(String, bool), (StatusCode, Json<Value>)> {
    let indexed = {
        let c = app.conn();
        indexed_project(&c, b.slug.as_deref(), b.path.as_deref()).map_err(fail)?
    };
    let (org, _) = app.organize();
    let slug = match (&b.slug, &indexed) {
        (Some(s), _) => s.clone(),
        (None, Some((s, _))) => s.clone(),
        (None, None) => return Err(not_found("no project has that folder")),
    };
    check_slug(&slug)?;
    if indexed.is_none() && !org.projects.contains_key(&slug) {
        return Err(not_found("no such project"));
    }
    let set = b.set;
    let opt_str = |k: &str| -> Result<Option<Option<String>>, (StatusCode, Json<Value>)> {
        match set.get(k) {
            None => Ok(None),
            Some(Value::Null) => Ok(Some(None)),
            Some(Value::String(s)) => Ok(Some(Some(s.clone()))),
            Some(_) => Err(bad(format!("{k} must be text or null"))),
        }
    };
    let category = opt_str("category")?;
    let status = match opt_str("status")? {
        Some(Some(s)) => Some(Some(organize::Status::parse(&s).ok_or_else(|| bad(format!("status must be one of {}", briefs::STATUSES.join(", "))))?)),
        Some(None) => Some(None),
        None => None,
    };
    let name = opt_str("name")?;
    let flag = |k: &str| set.get(k).and_then(Value::as_bool);
    let (pinned, hidden) = (flag("pinned"), flag("hidden"));
    if let Some(new) = &b.rename_slug {
        check_slug(new)?;
    }
    if let Some(into) = &b.merge_into {
        check_slug(into)?;
    }
    let folders_changed = !b.add_paths.is_empty() || !b.remove_paths.is_empty() || b.rename_slug.is_some() || b.merge_into.is_some();
    let library = app.cfg.library_dir.clone();
    let final_slug = app
        .edit_organize(|o| {
            // The first decision about a project the index found writes its folders down
            // with it, so the folders keep this slug from then on.
            if !o.projects.contains_key(&slug) {
                if let Some((_, folders)) = &indexed {
                    for f in folders {
                        o.add_path(&slug, f)?;
                    }
                }
                o.entry(&slug)?;
            }
            if let Some(c) = category {
                o.set_category(&slug, c.as_deref())?;
            }
            if let Some(s) = status {
                o.set_status(&slug, s)?;
            }
            if let Some(n) = name {
                o.set_name(&slug, n.as_deref())?;
            }
            if let Some(p) = pinned {
                o.set_pinned(&slug, p)?;
            }
            if let Some(h) = hidden {
                o.set_hidden(&slug, h)?;
            }
            for p in &b.add_paths {
                o.add_path(&slug, p)?;
            }
            for p in &b.remove_paths {
                o.remove_path(&slug, p)?;
            }
            let mut now = slug.clone();
            if let Some(new) = &b.rename_slug {
                o.rename(&now, new)?;
                organize::rename_brief(&library, &now, new)?;
                now = new.clone();
            }
            if let Some(into) = &b.merge_into {
                o.merge(&now, into)?;
                now = into.clone();
            }
            Ok(now)
        })
        .map_err(org_fail)?;
    Ok((final_slug, folders_changed))
}

/// Groups the folders again after organize.toml changed which folder is whose. No chat is read again and git is not asked.
fn regroup(app: &App) -> anyhow::Result<()> {
    let mut conn = crate::db::open(&app.db_path)?;
    index::rebuild_projects(&app.cfg, &mut conn, false)?;
    if let Err(e) = crate::memory::refresh_recall(app) {
        eprintln!("recall was not refreshed: {e:#}");
    }
    Ok(())
}

fn project_row(app: &App, slug: &str) -> anyhow::Result<Option<Value>> {
    let c = app.conn();
    Ok(effective_projects(app, &c)?.into_iter().find(|p| p["slug"] == slug))
}

async fn post_project(State(app): State<Shared>, Json(b): Json<ProjectBody>) -> ApiResult {
    let a = app.clone();
    tokio::task::spawn_blocking(move || {
        let (slug, regrouped) = apply_project(&a, b)?;
        if regrouped {
            regroup(&a).map_err(fail)?;
        }
        let mut row = project_row(&a, &slug).map_err(fail)?.ok_or_else(|| not_found("no such project"))?;
        row["reindexing"] = json!(false);
        row["regrouped"] = json!(regrouped);
        Ok(Json(row))
    })
    .await
    .map_err(fail)?
}

#[derive(Deserialize)]
struct BulkBody {
    slugs: Vec<String>,
    #[serde(default)]
    set: serde_json::Map<String, Value>,
}

async fn post_bulk(State(app): State<Shared>, Json(b): Json<BulkBody>) -> ApiResult {
    if b.set.keys().any(|k| k != "category" && k != "status") {
        return Err(bad("only category and status can be set for many projects at once"));
    }
    let a = app.clone();
    tokio::task::spawn_blocking(move || {
        let mut updated = 0;
        for slug in b.slugs {
            apply_project(&a, ProjectBody { slug: Some(slug), path: None, set: b.set.clone(), add_paths: vec![], remove_paths: vec![], rename_slug: None, merge_into: None })?;
            updated += 1;
        }
        Ok(Json(json!({"updated": updated})))
    })
    .await
    .map_err(fail)?
}

#[derive(Deserialize)]
struct ChatMove {
    id: String,
    /// The project to put the chat in; null lets its folder decide again.
    slug: Option<String>,
}

/// Puts one chat (with its sub-agent runs) in a project, whatever folder it ran in.
async fn post_chat(State(app): State<Shared>, Json(b): Json<ChatMove>) -> ApiResult {
    if let Some(s) = &b.slug {
        check_slug(s)?;
    }
    let a = app.clone();
    tokio::task::spawn_blocking(move || {
        let target = {
            use rusqlite::OptionalExtension;
            let c = a.conn();
            let parent: Option<Option<String>> =
                c.query_row("SELECT parent_id FROM sessions WHERE id = ?1", [&b.id], |r| r.get(0)).optional().map_err(fail)?;
            match parent {
                None => return Err(not_found("no such chat")),
                Some(Some(_)) => return Err(bad("this is a sub-agent run; move the chat it belongs to")),
                Some(None) => {}
            }
            match &b.slug {
                Some(slug) => Some((slug.clone(), indexed_project(&c, Some(slug), None).map_err(fail)?)),
                None => None,
            }
        };
        a.edit_organize(|o| {
            if let Some((slug, indexed)) = &target {
                if !o.projects.contains_key(slug) {
                    let Some((_, folders)) = indexed else {
                        return Err(organize::Error::NotFound(format!("there is no project \"{slug}\"")));
                    };
                    // As with any first decision about a project: write its folders down with it.
                    for f in folders {
                        o.add_path(slug, f)?;
                    }
                    o.entry(slug)?;
                }
            }
            o.move_chat(&b.id, b.slug.as_deref())
        })
        .map_err(org_fail)?;
        regroup(&a).map_err(fail)?;
        let c = a.conn();
        let mut v = one_session(&c, &b.id).map_err(fail)?;
        v["moved"] = json!(b.slug.is_some());
        Ok(Json(v))
    })
    .await
    .map_err(fail)?
}

// ---------- briefs and reviews ----------

fn doc_json(d: &briefs::Doc) -> Value {
    json!({"meta": d.meta, "markdown": d.markdown, "path": d.path})
}

#[derive(Deserialize)]
struct SlugQ {
    slug: String,
    budget: Option<usize>,
}

async fn list_briefs(State(app): State<Shared>) -> ApiResult {
    let a = app.clone();
    let v = blocking(move || {
        let known: std::collections::HashSet<String> = {
            let c = a.conn();
            effective_projects(&a, &c)?.iter().filter_map(|p| p["slug"].as_str().map(str::to_owned)).collect()
        };
        let now = briefs::now_unix();
        Ok(briefs::list_briefs(&a.cfg.library_dir)?
            .iter()
            .map(|d| {
                json!({"slug": d.name, "title": d.title(), "category": d.get("category"), "status": d.get("status"),
                       "monetization": d.get("monetization"), "refreshed": d.get("refreshed"), "age_days": d.age_days(now),
                       "bytes": d.markdown.len(), "has_project": known.contains(&d.name)})
            })
            .collect::<Vec<_>>())
    })
    .await?;
    Ok(Json(json!(v)))
}

/// The brain page's links: two projects are linked when one's brief names the
/// other (by slug or by the name before any bracket). `w` counts the mentions,
/// both ways added up. `words` is each brief's length, for the counters.
async fn brain(State(app): State<Shared>) -> ApiResult {
    let a = app.clone();
    let v = blocking(move || {
        let projects = {
            let c = a.conn();
            effective_projects(&a, &c)?
        };
        let terms: Vec<(String, Vec<String>)> = projects
            .iter()
            .filter_map(|p| {
                let slug = p["slug"].as_str()?;
                Some((slug.to_owned(), brain_terms(slug, p["name"].as_str().unwrap_or(""))))
            })
            .collect();
        let mut links: BTreeMap<(String, String), usize> = BTreeMap::new();
        let mut words: BTreeMap<String, usize> = BTreeMap::new();
        for d in briefs::list_briefs(&a.cfg.library_dir)? {
            if !terms.iter().any(|(s, _)| *s == d.name) {
                continue;
            }
            words.insert(d.name.clone(), d.markdown.split_whitespace().count());
            let text = d.markdown.to_lowercase();
            for (slug, ts) in &terms {
                if *slug == d.name {
                    continue;
                }
                let n = ts.iter().map(|t| mentions(&text, t)).max().unwrap_or(0);
                if n > 0 {
                    let key = if d.name < *slug { (d.name.clone(), slug.clone()) } else { (slug.clone(), d.name.clone()) };
                    *links.entry(key).or_default() += n;
                }
            }
        }
        let links: Vec<Value> = links.into_iter().map(|((a, b), w)| json!({"a": a, "b": b, "w": w})).collect();
        Ok(json!({"links": links, "words": words}))
    })
    .await?;
    Ok(Json(v))
}

/// The lowercase words a brief would use to name a project: its slug, the slug
/// with spaces, and its name up to the first bracket or plus. Under 4 letters is
/// too likely to be an ordinary word.
fn brain_terms(slug: &str, name: &str) -> Vec<String> {
    let head = name.split(['(', '+', '/', '[']).next().unwrap_or("").replace(['"', '\''], "");
    let mut out = Vec::new();
    for t in [slug.to_lowercase(), slug.replace('-', " ").to_lowercase(), head.trim().to_lowercase()] {
        if t.chars().count() >= 4 && !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

/// How often `needle` appears in `hay` as whole words.
fn mentions(hay: &str, needle: &str) -> usize {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric());
    hay.match_indices(needle)
        .filter(|(i, m)| !word(hay[..*i].chars().next_back()) && !word(hay[i + m.len()..].chars().next()))
        .count()
}

async fn get_brief(State(app): State<Shared>, Query(q): Query<SlugQ>) -> ApiResult {
    check_slug(&q.slug)?;
    let lib = app.cfg.library_dir.clone();
    match blocking(move || briefs::read_brief(&lib, &q.slug)).await? {
        Some(d) => Ok(Json(doc_json(&d))),
        None => Err(not_found("no brief yet")),
    }
}

#[derive(Deserialize)]
struct DocBody {
    slug: Option<String>,
    week: Option<String>,
    markdown: String,
}

async fn post_brief(State(app): State<Shared>, Json(b): Json<DocBody>) -> ApiResult {
    let slug = b.slug.ok_or_else(|| bad("slug is missing"))?;
    check_slug(&slug)?;
    let lib = app.cfg.library_dir.clone();
    let d = tokio::task::spawn_blocking(move || briefs::write_brief(&lib, &slug, &b.markdown, briefs::now_unix())).await.map_err(fail)?.map_err(bad)?;
    Ok(Json(json!({"path": d.path, "meta": d.meta})))
}

/// This project's entry in organize.toml, as the file would show it.
fn entry_text(app: &App, slug: &str) -> String {
    let (org, _) = app.organize();
    match org.projects.get(slug) {
        Some(e) => {
            let mut one = BTreeMap::new();
            one.insert(slug.to_owned(), e.clone());
            toml::to_string(&json!({"projects": one})).unwrap_or_default()
        }
        None => String::new(),
    }
}

async fn brief_prompt(State(app): State<Shared>, Query(q): Query<SlugQ>) -> ApiResult {
    check_slug(&q.slug)?;
    let a = app.clone();
    let v = blocking(move || {
        let lib = &a.cfg.library_dir;
        let current = briefs::read_brief(lib, &q.slug)?;
        let path = briefs::brief_path(lib, &q.slug)?;
        let title = current.as_ref().map(|d| d.title().to_owned()).unwrap_or_else(|| q.slug.clone());
        let fields = briefs::brief_instructions(lib, &q.slug, &title, current.as_deref(), briefs::now_unix())?;
        let command = format!("arqab brief {}", q.slug);
        Ok(json!({
            "prompt": format!("Run `{command}` and read what it prints: it is everything known about this project. Then write the brief to `{}`.\n{fields}", path.display()),
            "command": command, "path": path,
        }))
    })
    .await?;
    Ok(Json(v))
}

async fn brief_context(State(app): State<Shared>, Query(q): Query<SlugQ>) -> ApiResult {
    check_slug(&q.slug)?;
    let a = app.clone();
    let v = blocking(move || {
        let entry = entry_text(&a, &q.slug);
        let c = a.own_conn()?; // it also runs git, which may be slow
        let opts = briefs::ContextOptions { budget_chars: q.budget.unwrap_or(60_000).clamp(2_000, 400_000), organize: Some(&entry), ..Default::default() };
        let text = briefs::brief_context(&c, &a.cfg.library_dir, &q.slug, &opts)?;
        Ok(json!({"chars": text.chars().count(), "context": text}))
    })
    .await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct WeekQ {
    week: Option<String>,
    budget: Option<usize>,
}

fn week_of(q: &Option<String>) -> Result<briefs::Week, (StatusCode, Json<Value>)> {
    match q.as_deref() {
        None | Some("") => Ok(briefs::Week::of_unix(briefs::now_unix())),
        Some(w) => briefs::Week::parse(w).ok_or_else(|| bad(format!("\"{w}\" is not a week (write it like 2026-W49)"))),
    }
}

async fn list_reviews(State(app): State<Shared>) -> ApiResult {
    let lib = app.cfg.library_dir.clone();
    let v = blocking(move || {
        Ok(briefs::list_reviews(&lib)?
            .iter()
            .map(|d| json!({"week": d.name, "from": d.get("from"), "to": d.get("to"), "refreshed": d.get("refreshed")}))
            .collect::<Vec<_>>())
    })
    .await?;
    Ok(Json(json!(v)))
}

async fn get_review(State(app): State<Shared>, Query(q): Query<WeekQ>) -> ApiResult {
    let week = week_of(&q.week)?.to_string();
    let lib = app.cfg.library_dir.clone();
    match blocking(move || briefs::read_review(&lib, &week)).await? {
        Some(d) => Ok(Json(doc_json(&d))),
        None => Err(not_found("no review for that week")),
    }
}

async fn post_review(State(app): State<Shared>, Json(b): Json<DocBody>) -> ApiResult {
    let week = week_of(&b.week)?.to_string();
    let lib = app.cfg.library_dir.clone();
    let d = tokio::task::spawn_blocking(move || briefs::write_review(&lib, &week, &b.markdown, briefs::now_unix())).await.map_err(fail)?.map_err(bad)?;
    Ok(Json(json!({"path": d.path, "meta": d.meta})))
}

async fn review_prompt(State(app): State<Shared>, Query(q): Query<WeekQ>) -> ApiResult {
    let week = week_of(&q.week)?;
    let lib = app.cfg.library_dir.clone();
    let v = blocking(move || {
        let path = briefs::review_path(&lib, &week.to_string())?;
        let fields = briefs::review_instructions(&lib, week, briefs::now_unix())?;
        let command = format!("arqab review --week {week}");
        Ok(json!({
            "prompt": format!("Run `{command}` and read what it prints: every project and chat of that week. Then write the review to `{}`.\n{fields}", path.display()),
            "command": command, "path": path,
        }))
    })
    .await?;
    Ok(Json(v))
}

async fn review_context(State(app): State<Shared>, Query(q): Query<WeekQ>) -> ApiResult {
    let week = week_of(&q.week)?;
    let a = app.clone();
    let v = blocking(move || {
        let org_text = std::fs::read_to_string(a.org_path()).unwrap_or_default();
        let c = a.own_conn()?; // it also runs git, which may be slow
        let opts = briefs::ContextOptions { budget_chars: q.budget.unwrap_or(80_000).clamp(2_000, 400_000), organize: Some(&org_text), ..Default::default() };
        let text = briefs::review_context(&c, &a.cfg.library_dir, week, &opts)?;
        Ok(json!({"chars": text.chars().count(), "context": text}))
    })
    .await?;
    Ok(Json(v))
}

#[derive(Deserialize, Default)]
struct SessionsQ {
    project: Option<String>,
    /// A project's slug: its chats in every one of its folders.
    slug: Option<String>,
    source: Option<String>,
    /// `local` for this computer, or the name of an archived one.
    machine: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

fn list_sessions(c: &Connection, q: &SessionsQ) -> rusqlite::Result<Vec<Value>> {
    let mut stmt = c.prepare(
        "SELECT s.id, s.source, s.cwd, s.project_path, s.title, s.started_at, s.updated_at, s.message_count, s.machine, s.kind,
                (SELECT COUNT(*) FROM sessions k WHERE k.parent_id = s.id) AS subagents
         FROM sessions s
         WHERE s.parent_id IS NULL
           AND (?1 IS NULL OR s.project_path = ?1)
           AND (?6 IS NULL OR s.project_path = (SELECT path FROM projects WHERE slug = ?6))
           AND (?2 IS NULL OR s.source = ?2)
           AND (?3 IS NULL OR s.machine = ?3 OR (?3 = 'local' AND s.machine IS NULL))
         ORDER BY s.updated_at DESC LIMIT ?4 OFFSET ?5",
    )?;
    rows(&mut stmt, params![q.project, q.source, q.machine, q.limit.unwrap_or(50).clamp(0, 500), q.offset.unwrap_or(0).max(0), q.slug])
}

/// What every chat and sub-agent changed in the last few hours is doing now, with its
/// title and project when the index knows them (or the project its folder sits in).
async fn live_agents(State(app): State<Shared>) -> ApiResult {
    let cfg = app.cfg.clone();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let agents = tokio::task::spawn_blocking(move || crate::live::scan(&cfg, now)).await.map_err(fail)?;
    let v = with_db(&app, move |c| {
        let mut s = c.prepare_cached(
            "SELECT s.title, p.slug FROM sessions s LEFT JOIN projects p ON p.path = s.project_path WHERE s.id = ?1",
        )?;
        let mut projects: Vec<(String, String)> = c
            .prepare_cached("SELECT path, slug FROM projects WHERE slug IS NOT NULL")?
            .query_map([], |r| Ok((norm_path(&r.get::<_, String>(0)?), r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        projects.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
        let mut out = Vec::with_capacity(agents.len());
        for a in agents {
            let known: Option<(String, Option<String>)> = s.query_row([&a.id], |r| Ok((r.get(0)?, r.get(1)?))).ok();
            let (title, mut slug) = known.map_or((None, None), |(t, p)| (Some(t), p));
            if slug.is_none() {
                if let Some(cwd) = a.cwd.as_deref().map(norm_path) {
                    slug = projects.iter().find(|(p, _)| cwd == *p || cwd.starts_with(&format!("{p}/"))).map(|(_, s)| s.clone());
                }
            }
            let mut v = serde_json::to_value(&a).unwrap_or(Value::Null);
            v["title"] = json!(title.or(a.description.clone()));
            v["project"] = json!(slug);
            out.push(v);
        }
        Ok(out)
    })
    .await?;
    Ok(Json(json!({ "now": now, "agents": v })))
}

// ---------- control ----------

async fn hook(
    State(app): State<Shared>,
    axum::extract::Path(kind): axum::extract::Path<String>,
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<std::net::SocketAddr>,
    headers: axum::http::HeaderMap,
    body: String,
) -> Response {
    let key = headers.get("x-arqab-hook").and_then(|v| v.to_str().ok()).unwrap_or("");
    // A web page can reach 127.0.0.1 too, but it always sends an Origin.
    if !peer.ip().is_loopback() || headers.contains_key(header::ORIGIN) || !auth::same(key, &crate::control::hook_secret(&app.cfg.token)) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let input: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    let out = match kind.as_str() {
        "permission" => app.control.on_permission(&input).await,
        "stop" => app.control.at_stop(&input).await,
        "pretool" => app.control.on_pretool(&input),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    // Signed with the token so `arqab hook` knows the answer is really from Arqab.
    let body = out.to_string();
    let proof = crate::control::proof(&app.cfg.token, &body);
    ([(header::CONTENT_TYPE, "application/json".to_owned()), (header::HeaderName::from_static("x-arqab-proof"), proof)], body).into_response()
}

async fn control_state(State(app): State<Shared>) -> ApiResult {
    let mut v = app.control.snapshot();
    v["installed"] = json!(blocking(move || Ok(crate::control::installed(&app.cfg))).await?);
    Ok(Json(v))
}

/// Turns Stop, messages and approvals on or off: the same as `arqab hooks install` and `remove`.
async fn control_hooks(State(app): State<Shared>, Json(q): Json<AwayQ>) -> ApiResult {
    let a = app.clone();
    blocking(move || {
        let (settings, exe, home) = crate::control::hook_place(&a.cfg)?;
        crate::control::edit_settings(&settings, &exe, &home, !q.on)
    })
    .await?;
    control_state(State(app)).await
}

#[derive(Deserialize)]
struct DecideQ {
    id: u64,
    allow: bool,
}

async fn control_decide(State(app): State<Shared>, Json(q): Json<DecideQ>) -> ApiResult {
    if let Some(why) = app.control.refusal(q.id, q.allow) {
        return Err((StatusCode::CONFLICT, Json(json!({"error": why}))));
    }
    if !app.control.decide(q.id, q.allow) {
        return Err((StatusCode::NOT_FOUND, Json(json!({"error": "that prompt is no longer waiting"}))));
    }
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct SendQ {
    session: String,
    #[serde(default)]
    text: String,
}

fn valid_agent(id: &str) -> bool {
    id.starts_with("claude:") && id.len() < 200 && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '/' | '-' | '_'))
}

async fn control_send(State(app): State<Shared>, Json(q): Json<SendQ>) -> ApiResult {
    let text = q.text.trim();
    if !valid_agent(&q.session) || q.session.contains('/') {
        return Err(bad("messages go to a Claude Code chat (not a sub-agent)"));
    }
    if text.is_empty() || text.len() > 4000 {
        return Err(bad("write a message (up to 4000 characters)"));
    }
    app.control.send(&q.session, text);
    Ok(Json(json!({"ok": true})))
}

async fn control_stop(State(app): State<Shared>, Json(q): Json<SendQ>) -> ApiResult {
    if !valid_agent(&q.session) {
        return Err(bad("not an agent id"));
    }
    app.control.stop(&q.session);
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct AwayQ {
    on: bool,
}

async fn control_away(State(app): State<Shared>, Json(q): Json<AwayQ>) -> ApiResult {
    app.control.set_away(q.on);
    Ok(Json(app.control.snapshot()))
}

pub(crate) fn norm_path(p: &str) -> String {
    p.replace('\\', "/").trim_end_matches('/').to_lowercase()
}

async fn sessions(State(app): State<Shared>, Query(q): Query<SessionsQ>) -> ApiResult {
    let v = with_db(&app, move |c| list_sessions(c, &q)).await?;
    Ok(Json(json!(v)))
}

#[derive(Deserialize)]
struct SessionQ {
    id: String,
}

fn one_session(c: &Connection, id: &str) -> rusqlite::Result<Value> {
    let mut s = c.prepare_cached(
        "SELECT id, source, cwd, project_path, title, started_at, updated_at, message_count, machine, kind, parent_id, agent FROM sessions WHERE id = ?1",
    )?;
    let meta = rows(&mut s, [id])?.into_iter().next();
    let mut m = c.prepare_cached("SELECT idx, role, text, ts FROM messages WHERE session_id = ?1 ORDER BY idx")?;
    let mut k = c.prepare_cached("SELECT id, title, agent, message_count, started_at FROM sessions WHERE parent_id = ?1 ORDER BY started_at, id")?;
    Ok(json!({ "session": meta, "messages": rows(&mut m, [id])?, "subagents": rows(&mut k, [id])? }))
}

async fn session(State(app): State<Shared>, Query(q): Query<SessionQ>) -> ApiResult {
    let moved = app.organize().0.chats.contains_key(&q.id);
    let id = q.id.clone();
    let mut v = with_db(&app, move |c| one_session(c, &q.id)).await?;
    v["moved"] = json!(moved);
    if v["session"].is_null() {
        return Err((StatusCode::NOT_FOUND, Json(json!({"error": "no such chat"}))));
    }
    // A question asked with a tool is not among the messages.
    v["need"] = json!(crate::pulse::need_of(&app, &id).await);
    // What came out, when the last word was the agent's.
    let last = v["messages"].as_array().and_then(|m| m.last()).filter(|m| m["role"] == "assistant").and_then(|m| m["text"].as_str());
    v["outcome"] = json!(last.map(|t| crate::outcome::line(t, v["session"]["title"].as_str().unwrap_or(""))));
    Ok(Json(v))
}

#[derive(Deserialize)]
struct SearchQ {
    q: String,
    /// Only chats of this project (its slug).
    project: Option<String>,
    limit: Option<i64>,
}

/// Each word must appear (prefix match); quotes keep FTS syntax out of user input.
pub(crate) fn fts_query(q: &str) -> Option<String> {
    let terms: Vec<String> = q.split_whitespace().map(|t| format!("\"{}\"*", t.replace('"', "\"\""))).collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

fn search_chats(c: &Connection, query: &str, project: Option<&str>, limit: i64) -> rusqlite::Result<Vec<Value>> {
    let mut stmt = c.prepare(
        "SELECT s.id, s.source, s.title, s.project_path, s.updated_at, s.machine, f.idx,
                COALESCE(s.parent_id, s.id) AS chat_id, s.agent,
                (SELECT t.title FROM sessions t WHERE t.id = COALESCE(s.parent_id, s.id)) AS chat_title,
                highlight(messages_fts, 0, char(1), char(2)) AS snippet
         FROM messages_fts f JOIN sessions s ON s.id = f.session_id
         WHERE messages_fts MATCH ?1
           AND (?3 IS NULL OR s.project_path IN (SELECT path FROM projects WHERE slug = ?3))
         ORDER BY rank LIMIT ?2",
    )?;
    rows(&mut stmt, params![query, limit, project])
}

/// Cuts each found message down to the words around the hit.
fn quote_hits(mut found: Vec<Value>) -> Vec<Value> {
    for r in &mut found {
        if let Some(text) = r["snippet"].as_str() {
            // Mask the whole message first: half a key may not look like one.
            r["snippet"] = json!(around_hit(&crate::memory::mask_secrets(text)));
        }
    }
    found
}

/// The words around the first search mark, on one line, with marks kept in pairs.
fn around_hit(text: &str) -> String {
    const BEFORE: usize = 50;
    const AFTER: usize = 110;
    let hit = text.find('\u{1}').unwrap_or(0);
    let mut from = text[..hit].char_indices().rev().take(BEFORE).last().map_or(hit, |(i, _)| i);
    let mut to = text[hit..].char_indices().nth(AFTER).map_or(text.len(), |(i, _)| hit + i);
    if from > 0 {
        // Start and end on whole words where there are any.
        from = text[from..hit].find(char::is_whitespace).map_or(from, |i| from + i);
    }
    if to < text.len() {
        to = text[hit..to].rfind(char::is_whitespace).filter(|i| *i > 0).map_or(to, |i| hit + i);
    }
    let mut out = text[from..to].split_whitespace().collect::<Vec<_>>().join(" ");
    if out.matches('\u{1}').count() > out.matches('\u{2}').count() {
        out.push('\u{2}');
    }
    format!("{}{out}{}", if from > 0 { "…" } else { "" }, if to < text.len() { "…" } else { "" })
}

/// Lowercase and without accents, so "Cafe" finds "CAFÉ". The message index does the same by itself.
fn plain_letters(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'à'..='å' | 'ā' | 'ă' | 'ą' => out.push('a'),
            'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => out.push('c'),
            'ď' | 'đ' => out.push('d'),
            'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => out.push('e'),
            'ĝ' | 'ğ' | 'ġ' | 'ģ' => out.push('g'),
            'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => out.push('i'),
            'ĺ' | 'ļ' | 'ľ' | 'ł' => out.push('l'),
            'ñ' | 'ń' | 'ņ' | 'ň' => out.push('n'),
            'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => out.push('o'),
            'ŕ' | 'ŗ' | 'ř' => out.push('r'),
            'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => out.push('s'),
            'ţ' | 'ť' | 'ț' => out.push('t'),
            'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => out.push('u'),
            'ý' | 'ÿ' => out.push('y'),
            'ź' | 'ż' | 'ž' => out.push('z'),
            'ß' => out.push_str("ss"),
            'æ' => out.push_str("ae"),
            'œ' => out.push_str("oe"),
            '\u{300}'..='\u{36f}' => {} // an accent written as a letter of its own
            c => out.push(c),
        }
    }
    out
}

fn search_words(s: &str) -> Vec<String> {
    plain_letters(s).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_owned).collect()
}

/// Chats whose title has at least `least` of the words, the closest title first, then the newest.
/// A word counts where it starts one in the title; three letters or more also count inside one.
fn search_titles(c: &Connection, words: &[String], least: usize, project: Option<&str>, limit: usize) -> rusqlite::Result<Vec<Value>> {
    if words.is_empty() {
        return Ok(vec![]);
    }
    let mut stmt = c.prepare_cached(
        "SELECT id, source, title, project_path, updated_at, machine, NULL AS idx, id AS chat_id, agent, title AS chat_title, NULL AS snippet
         FROM sessions
         WHERE parent_id IS NULL
           AND (?1 IS NULL OR project_path IN (SELECT path FROM projects WHERE slug = ?1))
         ORDER BY updated_at DESC",
    )?;
    let asked = words.join(" ");
    let mut found = Vec::new();
    for r in rows(&mut stmt, params![project])? {
        let title = search_words(r["title"].as_str().unwrap_or(""));
        let starts = words.iter().filter(|w| title.iter().any(|t| t.starts_with(w.as_str()))).count();
        let has = words.iter().filter(|w| title.iter().any(|t| t.starts_with(w.as_str()) || (w.chars().count() > 2 && t.contains(w.as_str())))).count();
        if has < least.max(1) {
            continue;
        }
        let line = title.join(" ");
        let way = if line == asked { 0 } else if line.starts_with(&asked) { 1 } else if line.contains(&asked) { 2 } else { 3 };
        found.push(((words.len() - has, way, words.len() - starts), r));
    }
    found.sort_by_key(|(k, _)| *k); // keeps the newest first among equals
    Ok(found.into_iter().take(limit).map(|(_, r)| r).collect())
}

/// Words that say nothing about what is looked for, when a whole question was typed.
const SMALL_WORDS: &str = " a about an and any are as at be by can did do does for from had has have how i in is it its me my of on or our so than that the their them then there these they this to us was we were what when where which who why will with would you your ";

/// The words that were meant: one letter wrong, missing or too many, or two that changed places, in a word of five or more that no chat has.
/// It looks through the titles and through the words of every chat that start with the same letter, and stops
/// looking after a tenth of a second. None when nothing had to be put right.
fn meant(c: &Connection, words: &[String]) -> rusqlite::Result<Option<Vec<String>>> {
    fn near(a: &[char], b: &[char]) -> bool {
        let same = a.iter().zip(b).take_while(|(x, y)| x == y).count();
        let (a, b) = (&a[same..], &b[same..]);
        let swapped = a.len() > 1 && a.len() == b.len() && a[0] == b[1] && a[1] == b[0] && a[2..] == b[2..];
        swapped || a.len().abs_diff(b.len()) <= 1 && (a.is_empty() || b.is_empty() || a[1..] == b[1..] || a[1..] == *b || *a == b[1..])
    }
    let until = std::time::Instant::now() + std::time::Duration::from_millis(100);
    let mut titles = std::collections::BTreeSet::new();
    let mut stmt = c.prepare_cached("SELECT title FROM sessions WHERE parent_id IS NULL AND title IS NOT NULL")?;
    for t in stmt.query_map([], |r| r.get::<_, String>(0))? {
        titles.extend(search_words(&t?));
    }
    // Lives with this connection only; the index itself is not touched.
    c.execute_batch("CREATE VIRTUAL TABLE IF NOT EXISTS temp.chat_words USING fts5vocab('main', 'messages_fts', 'row')")?;
    let mut from = c.prepare_cached("SELECT term, doc FROM temp.chat_words WHERE term >= ?1 AND term < ?2")?;
    let (mut out, mut changed) = (Vec::new(), false);
    for w in words {
        let a: Vec<char> = w.chars().collect();
        let known = titles.range(w.clone()..).next().is_some_and(|t| t.starts_with(w.as_str())) || from.query(params![w, format!("{w}\u{10ffff}")])?.next()?.is_some();
        if known || a.len() < 5 {
            out.push(w.clone());
            continue;
        }
        let mut best = titles.iter().find(|k| near(&a, &k.chars().collect::<Vec<_>>())).cloned();
        if best.is_none() {
            let mut most = 0;
            let mut rows = from.query(params![a[0].to_string(), format!("{}\u{10ffff}", a[0])])?;
            while let Some(r) = rows.next()? {
                let (term, doc): (String, i64) = (r.get(0)?, r.get(1)?);
                if doc > most && near(&a, &term.chars().collect::<Vec<_>>()) {
                    (best, most) = (Some(term), doc);
                }
                if std::time::Instant::now() > until {
                    break;
                }
            }
        }
        changed |= best.is_some();
        out.push(best.unwrap_or_else(|| w.clone()));
    }
    Ok(changed.then_some(out))
}

/// Titles first, then words inside chats. When no chat has every word, the closest ones, marked `close`:
/// first those with every word that matters, then those with a word put right, then those with some of them.
fn find_chats(c: &Connection, q: &str, project: Option<&str>, limit: i64) -> rusqlite::Result<Vec<Value>> {
    let Some(query) = fts_query(q) else { return Ok(vec![]) };
    let limit = limit.clamp(0, 200);
    let look = |words: &[String], least: usize, query: &str| -> rusqlite::Result<Vec<Value>> {
        let mut out = search_titles(c, words, least, project, limit as usize)?;
        let left = limit - out.len() as i64;
        out.extend(search_chats(c, query, project, left)?);
        Ok(out)
    };
    let words = search_words(q);
    let mut found = look(&words, words.len(), &query)?;
    if !found.is_empty() || words.is_empty() {
        return Ok(found);
    }
    let told: Vec<String> = words.iter().filter(|w| !SMALL_WORDS.contains(&format!(" {w} "))).cloned().collect();
    let told = if told.is_empty() { words } else { told };
    let quoted = |words: &[String]| words.iter().map(|w| format!("\"{w}\"*")).collect::<Vec<_>>();
    let terms = quoted(&told);
    found = look(&told, told.len(), &terms.join(" "))?;
    if found.is_empty() {
        if let Some(right) = meant(c, &told)? {
            found = look(&right, right.len(), &quoted(&right).join(" "))?;
            // Said with every hit, so the page can ask "Did you mean" and mark these words.
            for r in &mut found {
                r["meant"] = json!(right.join(" "));
            }
        }
    }
    if found.is_empty() && told.len() > 1 {
        found = look(&told, told.len().div_ceil(2), &terms.join(" OR "))?;
        found.truncate(20);
    }
    for r in &mut found {
        r["close"] = json!(true);
    }
    Ok(found)
}

async fn search(State(app): State<Shared>, Query(q): Query<SearchQ>) -> ApiResult {
    let found = with_db(&app, move |c| find_chats(c, &q.q, q.project.as_deref(), q.limit.unwrap_or(40))).await?;
    let v = blocking(move || Ok(quote_hits(found))).await?;
    Ok(Json(json!(v)))
}

#[derive(Deserialize)]
struct SyncBody {
    #[serde(default)]
    adopt: bool,
}

async fn skills_sync(State(app): State<Shared>, Json(b): Json<SyncBody>) -> ApiResult {
    let report = skills::sync(&app.cfg, b.adopt).map_err(fail)?;
    crate::skillwatch::changed();
    Ok(Json(json!(report)))
}

#[derive(Deserialize)]
struct NewSkill {
    name: String,
    #[serde(default)]
    description: String,
}

async fn skills_create(State(app): State<Shared>, Json(b): Json<NewSkill>) -> ApiResult {
    let dir = skills::create(&app.cfg, &b.name, &b.description).map_err(|e| (StatusCode::BAD_REQUEST, Json(json!({"error": e.to_string()}))))?;
    let report = skills::sync(&app.cfg, false).map_err(fail)?;
    crate::skillwatch::changed();
    Ok(Json(json!({ "path": dir, "sync": report })))
}

async fn reindex(State(app): State<Shared>) -> ApiResult {
    let report = run_index(app).await.map_err(fail)?;
    Ok(Json(json!(report)))
}

/// Re-indexes in the background thread pool; only one index runs at a time.
pub async fn run_index(app: Shared) -> anyhow::Result<Option<index::Report>> {
    if app.indexing.swap(true, Ordering::SeqCst) {
        return Ok(None);
    }
    let a = app.clone();
    let result = tokio::task::spawn_blocking(move || {
        // First what the first question needs: the indexer keeps the disk busy for a while.
        if let Err(e) = crate::memory::warm(&a) {
            eprintln!("recall is not ready: {e:#}");
        }
        let mut conn = crate::db::open(&a.db_path)?;
        let report = index::run(&a.cfg, &mut conn)?;
        match crate::memory::refresh_recall(&a) {
            Ok(saving) => drop(saving.map(|s| s.join())),
            Err(e) => eprintln!("recall was not refreshed: {e:#}"),
        }
        anyhow::Ok(report)
    })
    .await;
    app.indexing.store(false, Ordering::SeqCst);
    Ok(Some(result??))
}

// ---------- UI ----------

async fn static_file(State(app): State<Shared>, req: Request) -> Response {
    let mut path = req.uri().path().trim_start_matches('/').to_owned();
    if path == "api" || path.starts_with("api/") {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "This Arqab has no such address. It may need an update."}))).into_response();
    }
    if path.is_empty() || !path.contains('.') {
        path = "index.html".into(); // the app handles its own routes
    }
    if path.contains("..") {
        return StatusCode::NOT_FOUND.into_response();
    }
    let bytes: Option<Vec<u8>> = match &app.cfg.ui_dir {
        Some(dir) => std::fs::read(dir.join(&path)).ok(),
        None => Ui::get(&path).map(|f| f.data.into_owned()),
    };
    match bytes {
        Some(b) => {
            let mime = mime_guess::from_path(&path).first_or_octet_stream();
            Response::builder()
                .header(header::CONTENT_TYPE, mime.as_ref())
                .header(header::CACHE_CONTROL, "no-cache")
                .header("X-Content-Type-Options", "nosniff")
                .header("Referrer-Policy", "no-referrer")
                .header("Content-Security-Policy", "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; frame-ancestors 'none'; base-uri 'none'; form-action 'self'")
                .body(Body::from(b))
                .unwrap()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fts_quotes_input() {
        assert_eq!(fts_query("rust \"axum"), Some("\"rust\"* \"\"\"axum\"*".into()));
        assert_eq!(fts_query("   "), None);
    }

    #[test]
    fn brain_finds_whole_word_mentions() {
        assert_eq!(brain_terms("ktr-kettlemoss-tea-rooms", "KTR Kettlemoss Tea Rooms (ex \"Steepleaf\")"),
                   vec!["ktr-kettlemoss-tea-rooms", "ktr kettlemoss tea rooms"]);
        assert_eq!(brain_terms("pebble", "Pebble helper + HQ"), vec!["pebble", "pebble helper"]);
        assert!(brain_terms("hq", "HQ").is_empty());
        let text = "see ktr-kettlemoss-tea-rooms. pebble, not pebbles or epebble; (pebble)";
        assert_eq!(mentions(text, "ktr-kettlemoss-tea-rooms"), 1);
        assert_eq!(mentions(text, "pebble"), 2);
        assert_eq!(mentions("é pebble", "pebble"), 1);
    }

    fn sample() -> (std::path::PathBuf, Connection) {
        let dir = std::env::temp_dir().join(format!("arqab-web-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&dir);
        let c = crate::db::open(&dir.join("arqab.sqlite")).unwrap();
        c.execute_batch(
            "INSERT INTO sessions (id, source, title, updated_at, message_count, origin, machine) VALUES
               ('claude:1', 'claude', 'here', 30, 1, 'a', NULL),
               ('claude:1@old-pc', 'claude', 'copy', 20, 1, 'b', 'old-pc'),
               ('codex:2@old-pc', 'codex', 'there', 10, 1, 'c', 'old-pc');
             INSERT INTO messages (session_id, idx, role, text) VALUES ('claude:1@old-pc', 0, 'user', 'stripe webhook');
             INSERT INTO messages_fts (text, session_id, idx) VALUES ('stripe webhook', 'claude:1@old-pc', 0);",
        )
        .unwrap();
        (dir, c)
    }

    fn ids(v: &[Value]) -> Vec<&str> {
        v.iter().map(|r| r["id"].as_str().unwrap()).collect()
    }

    #[test]
    fn your_choices_win_over_a_brief_and_organize_only_projects_are_listed() {
        let (dir, c) = sample();
        c.execute_batch(
            "INSERT INTO projects (path, name, slug, aliases) VALUES ('C:/code/a', 'a', 'alpha', '[]'), ('C:/code/b', 'b', 'beta', '[]');",
        )
        .unwrap();
        let lib = dir.join("lib");
        std::fs::create_dir_all(lib.join("briefs")).unwrap();
        std::fs::write(
            lib.join("organize.toml"),
            "version = 1
[[categories]]
id = \"products\"
name = \"Products\"
[[categories]]
id = \"rnd\"
name = \"R&D\"
             [projects.alpha]
category = \"rnd\"
[projects.gamma]
name = \"Gamma\"
status = \"next\"
hidden = true
",
        )
        .unwrap();
        std::fs::write(lib.join("briefs").join("alpha.md"), "---
category: products
status: now
---
x").unwrap();
        std::fs::write(lib.join("briefs").join("beta.md"), "---
category: products
status: parked
monetization: ads
---
x").unwrap();
        let cfg = Config { library_dir: lib, ..Config::default() };
        let app = App::new(cfg, crate::db::open(&dir.join("arqab.sqlite")).unwrap(), dir.join("arqab.sqlite"));
        let all = effective_projects(&app, &c).unwrap();
        let get = |slug: &str| all.iter().find(|p| p["slug"] == slug).unwrap().clone();
        let (a, b, g) = (get("alpha"), get("beta"), get("gamma"));
        assert_eq!((a["category"].as_str(), a["category_source"].as_str()), (Some("rnd"), Some("user")));
        assert_eq!((a["status"].as_str(), a["status_source"].as_str()), (Some("now"), Some("brief")));
        assert_eq!((b["category"].as_str(), b["category_source"].as_str()), (Some("products"), Some("brief")));
        assert_eq!(b["brief"]["monetization"], "ads");
        assert_eq!((g["name"].as_str(), g["chats"].as_i64(), g["hidden"].as_bool()), (Some("Gamma"), Some(0), Some(true)));
        let q = |category: &str| ProjectsQ { category: Some(category.into()), ..Default::default() };
        assert_eq!(filter_projects(all.clone(), &q("products")).len(), 1);
        assert_eq!(filter_projects(all.clone(), &ProjectsQ::default()).len(), 2, "hidden projects are left out");
        assert_eq!(filter_projects(all, &ProjectsQ { hidden: Some("1".into()), status: Some("next".into()), ..Default::default() }).len(), 1);
        drop((c, app));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_hit_is_cut_on_words_with_its_marks_in_pairs() {
        assert_eq!(around_hit("short \u{1}hit\u{2} text"), "short \u{1}hit\u{2} text");
        let long = format!("{}\u{1}hit\u{2} {}", "före ".repeat(40), "after ".repeat(60));
        let cut = around_hit(&long);
        assert!(cut.starts_with("…före") && cut.contains("\u{1}hit\u{2} after") && cut.ends_with("after…"), "{cut}");
        assert!(cut.chars().count() < 170);
        let wide = around_hit(&format!("\u{1}{}\u{2}", "é".repeat(400)));
        assert_eq!((wide.matches('\u{1}').count(), wide.matches('\u{2}').count()), (1, 1));
        assert_eq!(around_hit(""), "");
    }

    #[test]
    fn changes_come_from_our_own_page() {
        let h = |list: &[(&'static str, &'static str)]| list.iter().map(|(k, v)| (header::HeaderName::from_static(k), header::HeaderValue::from_static(v))).collect::<axum::http::HeaderMap>();
        assert!(from_own_page(&h(&[])));
        assert!(from_own_page(&h(&[("sec-fetch-site", "same-origin"), ("origin", "http://localhost:7777")])));
        assert!(!from_own_page(&h(&[("sec-fetch-site", "same-site"), ("origin", "http://localhost:3000"), ("host", "localhost:7777")])));
        assert!(!from_own_page(&h(&[("origin", "http://localhost:3000"), ("host", "localhost:7777")])));
        assert!(!from_own_page(&h(&[("origin", "null"), ("host", "localhost:7777")])));
        assert!(from_own_page(&h(&[("origin", "https://pc.tail.ts.net:8443"), ("host", "pc.tail.ts.net:8443")])));
    }

    #[tokio::test]
    async fn every_answer_is_masked_except_what_you_edit() {
        use tower::ServiceExt;
        let secret = || async { Json(json!({"text": "postgres://owner:Zebra77longpass@db.example.com/app", "n": 3})) };
        let app: Router = Router::new().route("/sessions", get(secret)).route("/brief", get(secret)).layer(middleware::from_fn(hide_secrets));
        for (path, hidden) in [("/sessions", true), ("/brief", false)] {
            let res = app.clone().oneshot(Request::builder().uri(path).body(Body::empty()).unwrap()).await.unwrap();
            let body = String::from_utf8(axum::body::to_bytes(res.into_body(), 1 << 20).await.unwrap().to_vec()).unwrap();
            assert_eq!(!body.contains("Zebra77"), hidden, "{path}: {body}");
            assert!(body.contains("\"n\":3"));
        }
    }

    #[test]
    fn search_and_chats_hide_passwords() {
        let (dir, c) = sample();
        c.execute("INSERT INTO messages (session_id, idx, role, text) VALUES ('claude:1', 90, 'user', 'use postgres://owner:Zebra77longpass@db.example.com/app for the import')", []).unwrap();
        c.execute("INSERT INTO messages_fts (rowid, text, session_id, idx) SELECT rowid, text, session_id, idx FROM messages WHERE idx = 90", []).unwrap();
        for q in ["import", "db.example.com", "Zebra77longpass"] {
            let hits = quote_hits(search_chats(&c, &fts_query(q).unwrap(), None, 10).unwrap());
            assert!(!hits.is_empty(), "{q}");
            assert!(!json!(hits).to_string().contains("Zebra77"), "{q}: {hits:?}");
        }
        drop(c);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn search_finds_titles_first_then_words_then_the_closest() {
        let (dir, c) = sample();
        c.execute_batch(
            "INSERT INTO sessions (id, source, title, updated_at, message_count, origin, parent_id) VALUES
               ('t:price', 'claude', 'A price for forty bakeries at once', 50, 1, 'a', NULL),
               ('t:cafe', 'claude', 'Café orders before noon', 40, 1, 'a', NULL),
               ('t:talk', 'claude', 'Monday', 60, 1, 'a', NULL),
               ('t:child', 'claude', 'A price for a helper', 70, 1, 'a', 't:talk');
             INSERT INTO messages (session_id, idx, role, text) VALUES ('t:talk', 4, 'user', 'the bakeries want one invoice, said Odalie');
             INSERT INTO messages_fts (rowid, text, session_id, idx) SELECT rowid, text, session_id, idx FROM messages WHERE session_id = 't:talk';",
        )
        .unwrap();
        let find = |q: &str| quote_hits(find_chats(&c, q, None, 40).unwrap());
        // The whole title, a part of it, the middle of a word, and another order.
        for q in ["A price for forty bakeries at once", "forty bakeries", "akeri", "bakeries forty", "for", "forty bakeries at once?"] {
            assert_eq!(find(q)[0]["id"], "t:price", "{q}");
            assert!(find(q)[0]["close"].is_null(), "{q}");
        }
        // A wrong accent or capital, both ways round.
        for q in ["CAFE Orders", "cafè", "cafe\u{301}", "ÓRDERS"] {
            assert_eq!(ids(&find(q)), ["t:cafe"], "{q}");
        }
        // One letter wrong: in a title, and in what was said inside a chat.
        assert_eq!((ids(&find("bakeryes"))[0], find("bakeryes")[0]["close"].as_bool()), ("t:price", Some(true)));
        assert_eq!((find("bakereis")[0]["meant"].as_str(), find("forty bakeryes")[0]["meant"].as_str(), find("bakeries")[0]["meant"].is_null()), (Some("bakeries"), Some("forty bakeries"), true));
        for q in ["invoce", "invoise", "invoicce", "the invoce odalie"] {
            assert_eq!(ids(&find(q)), ["t:talk"], "{q}");
        }
        assert!(find("zzzzzz").is_empty());
        // Only inside a chat; and a title stands before it when both match.
        let inside = find("invoice");
        assert_eq!((ids(&inside), inside[0]["idx"].as_i64()), (vec!["t:talk"], Some(4)));
        assert!(inside[0]["snippet"].as_str().unwrap().contains("\u{1}invoice\u{2}"));
        assert_eq!(ids(&find("bakeries")), ["t:price", "t:talk"]);
        // No chat has all of it: the closest, and it says so. Nothing alike stays nothing.
        let own = find("what price did I offer the bakeries");
        assert_eq!((own[0]["id"].as_str(), own[0]["close"].as_bool()), (Some("t:price"), Some(true)));
        assert!(find("zeppelin").is_empty() && find("zeppelin hangar").is_empty() && find("  ").is_empty() && find("?!").is_empty());
        assert_eq!(find_chats(&c, "bakeries", None, 1).unwrap().len(), 1);
        assert!(find_chats(&c, "forty", Some("nowhere"), 40).unwrap().is_empty());
        drop(c);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn chats_say_which_computer_they_are_from() {
        let (dir, c) = sample();
        let all = list_sessions(&c, &SessionsQ::default()).unwrap();
        assert_eq!(ids(&all), ["claude:1", "claude:1@old-pc", "codex:2@old-pc"]);
        assert_eq!(all[0]["machine"], Value::Null);
        assert_eq!(all[1]["machine"], "old-pc");

        let q = |m: &str| SessionsQ { machine: Some(m.into()), ..Default::default() };
        assert_eq!(ids(&list_sessions(&c, &q("local")).unwrap()), ["claude:1"]);
        assert_eq!(ids(&list_sessions(&c, &q("old-pc")).unwrap()), ["claude:1@old-pc", "codex:2@old-pc"]);
        assert!(list_sessions(&c, &q("nope")).unwrap().is_empty());

        assert_eq!(one_session(&c, "claude:1@old-pc").unwrap()["session"]["machine"], "old-pc");
        let hits = search_chats(&c, &fts_query("stripe").unwrap(), None, 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0]["machine"], "old-pc");
        drop(c);
        let _ = std::fs::remove_dir_all(dir);
    }
}
