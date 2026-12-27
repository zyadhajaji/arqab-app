//! Every project has its own fold: one of the pieces of the brain baked into `ui/assets/folds` (see `folds.json` there, made by
//! the baker together with the pictures). A project keeps its fold for good, also when it changes its area or others come and go;
//! a new project gets a free one, the nearest to where its area lies on the brain as you face it. A fold is one of 8 outlines
//! (fold % 8: curl, crescent, two lobes, ridge, ring, hook, fan, knot) with one of 5 reliefs (fold % 5), and two projects of one
//! area never share an outline while another is free. `folds-2.json` in the library remembers who has which: the folds were
//! drawn anew once, so what `folds.json` held before is not read any more. The pages only show the picture: `ui/lib/fold.js`.

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

const TABLE: &str = include_str!("../ui/assets/folds/folds.json");
static LOCK: Mutex<()> = Mutex::new(());

/// Where each fold lies: from left (-1) to right (1) as you face the brain, and how high.
fn table() -> Vec<(f64, f64)> {
    let v: Vec<Value> = serde_json::from_str(TABLE).unwrap_or_default();
    v.iter().map(|f| (f["x"].as_f64().unwrap_or(0.0), f["y"].as_f64().unwrap_or(0.0))).collect()
}

/// The fold for a project that has none: one nobody has, else one of those the fewest have; of these the nearest to the home
/// of its area. `area`: which of how many areas, in the order of the list. The Mind seats its areas by the same rule
/// (`mapRegions` in ui/lib/mind/regions.js).
fn free(held: &BTreeMap<String, u8>, table: &[(f64, f64)], area: Option<(usize, usize)>, taken: &[bool; OUTLINES]) -> u8 {
    let mut used = vec![0usize; table.len()];
    for f in held.values() {
        if let Some(u) = used.get_mut(*f as usize) {
            *u += 1;
        }
    }
    let least = used.iter().copied().min().unwrap_or(0);
    let (x, y) = match area {
        Some((i, n)) if n > 1 => (2.0 * i as f64 / (n - 1) as f64 - 1.0, [0.26, 0.02, 0.36, 0.12][i % 4]),
        _ => (0.0, 0.15),
    };
    let far = |f: usize| (table[f].0 - x).hypot((table[f].1 - y) * 0.7);
    // An outline its area has already costs more than any distance.
    let cost = |f: usize| far(f) + if taken[f % OUTLINES] { 100.0 } else { 0.0 };
    (0..table.len()).filter(|f| used[*f] == least).min_by(|a, b| cost(*a).total_cmp(&cost(*b))).unwrap_or(0) as u8
}

/// How many outlines the folds have: fold % OUTLINES is its outline.
pub const OUTLINES: usize = 8;

/// Gives every project its fold and remembers the new ones. `projects`: (slug, its area among how many).
pub fn give(held: &mut BTreeMap<String, u8>, projects: &[(String, Option<(usize, usize)>)]) -> bool {
    let table = table();
    let mut new = false;
    for (slug, area) in projects {
        if !table.is_empty() && !held.contains_key(slug) {
            // The outlines the other projects of its area have.
            let mut taken = [false; OUTLINES];
            for (other, a) in projects {
                if let (true, Some(f)) = (area.is_some() && a.map(|x| x.0) == area.map(|x| x.0), held.get(other)) {
                    taken[*f as usize % OUTLINES] = true;
                }
            }
            let f = free(held, &table, *area, &taken);
            held.insert(slug.clone(), f);
            new = true;
        }
    }
    new
}

const FILE: &str = "folds-2.json";

fn load(library: &Path) -> BTreeMap<String, u8> {
    std::fs::read(library.join(FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Writes `fold` into every project of the list. `areas`: the ids of the areas in their order.
pub fn mark(library: &Path, areas: &[String], projects: &mut [Value]) {
    let _one = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut held = load(library);
    let list: Vec<(String, Option<(usize, usize)>)> = projects
        .iter()
        .filter_map(|p| {
            let top = p["category"].as_str().and_then(|c| c.split('/').next());
            Some((p["slug"].as_str()?.to_owned(), top.and_then(|t| areas.iter().position(|a| a == t)).map(|i| (i, areas.len()))))
        })
        .collect();
    if give(&mut held, &list) {
        // Written beside and moved over, so a fold is never lost to a half-written file.
        let tmp = library.join("folds-2.json.new");
        if serde_json::to_vec(&held).ok().and_then(|b| std::fs::write(&tmp, b).ok()).is_some() {
            let _ = std::fs::rename(&tmp, library.join(FILE));
        }
    }
    for p in projects.iter_mut() {
        if let Some(f) = p["slug"].as_str().and_then(|s| held.get(s)) {
            p["fold"] = Value::from(*f);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn p(slug: &str, area: usize) -> (String, Option<(usize, usize)>) {
        (slug.to_owned(), Some((area, 4)))
    }

    #[test]
    fn a_project_keeps_its_fold_and_a_new_one_gets_a_free_one() {
        let mut held = BTreeMap::new();
        assert!(give(&mut held, &[p("crumbledesk", 1), p("tandemoose", 0), p("ploverbell", 0)]));
        let first = held.clone();
        assert_eq!(first.values().collect::<std::collections::HashSet<_>>().len(), 3, "three projects, three folds");
        // Others come, one changes its area, one is gone from the list: nobody's fold changes.
        assert!(give(&mut held, &[p("kettlemoss", 0), p("crumbledesk", 3), p("ploverbell", 0)]));
        for (slug, fold) in &first {
            assert_eq!(held[slug], *fold, "{slug} kept its fold");
        }
        assert!(!first.values().any(|f| *f == held["kettlemoss"]), "the new project's fold was free");
        assert!(!give(&mut held, &[p("kettlemoss", 2)]), "nothing new, nothing written");
        // More projects than folds: every fold is taken once before one is taken twice.
        let many: Vec<_> = (0..table().len() - 4).map(|i| p(&format!("p{i}"), i % 4)).collect();
        give(&mut held, &many);
        assert_eq!(held.values().collect::<std::collections::HashSet<_>>().len(), table().len());
        give(&mut held, &[p("one-more", 0)]);
        assert!((held["one-more"] as usize) < table().len());
    }

    #[test]
    fn projects_of_one_area_never_share_an_outline_while_another_is_free() {
        let mut held = BTreeMap::new();
        // Eight in one area: eight outlines. Four areas of eight: no fold twice, and still no outline twice in an area.
        let list: Vec<_> = (0..32).map(|i| p(&format!("p{i}"), i % 4)).collect();
        for upto in [8, 20, 32] {
            give(&mut held, &list[..upto]);
        }
        assert_eq!(held.values().collect::<std::collections::HashSet<_>>().len(), 32);
        for area in 0..4 {
            let outlines: Vec<usize> = (0..32).filter(|i| i % 4 == area).map(|i| held[&format!("p{i}")] as usize % OUTLINES).collect();
            assert_eq!(outlines.iter().collect::<std::collections::HashSet<_>>().len(), 8, "area {area}: {outlines:?}");
        }
        // A ninth in the area has to share an outline, and still gets a fold nobody has.
        give(&mut held, &[p("p0", 0), p("ninth", 0)]);
        assert!(!(0..32).any(|i| held[&format!("p{i}")] == held["ninth"]));
        // Every fold is its own pair of outline and relief.
        let pairs: std::collections::HashSet<_> = (0..table().len()).map(|f| (f % OUTLINES, f % 5)).collect();
        assert_eq!(pairs.len(), 40);
    }

    #[test]
    fn two_projects_of_one_area_lie_near_each_other_and_the_file_remembers() {
        let t = table();
        assert_eq!(t.len(), 40);
        let mut held = BTreeMap::new();
        give(&mut held, &[p("left-a", 0), p("left-b", 0), p("right-a", 3)]);
        assert!(t[held["left-a"] as usize].0 < 0.0 && t[held["left-b"] as usize].0 < 0.0 && t[held["right-a"] as usize].0 > 0.0);
        let dir = std::env::temp_dir().join(format!("arqab-folds-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let areas = vec!["clients".to_owned(), "products".to_owned()];
        let mut a = vec![json!({"slug": "crumbledesk", "category": "products"}), json!({"slug": "loose"})];
        mark(&dir, &areas, &mut a);
        let mut b = vec![json!({"slug": "new", "category": "products"}), json!({"slug": "crumbledesk", "category": "clients/sub"})];
        mark(&dir, &areas, &mut b);
        assert_eq!(a[0]["fold"], b[1]["fold"]);
        assert_ne!(b[0]["fold"], b[1]["fold"]);
        assert!(a[1]["fold"].is_u64());
        // The folds were drawn anew once: what the old file says is not read, the new file is kept for good.
        std::fs::write(dir.join("folds.json"), br#"{"crumbledesk":39,"new":39}"#).unwrap();
        let mut c = vec![json!({"slug": "crumbledesk", "category": "products"}), json!({"slug": "new", "category": "products"})];
        mark(&dir, &areas, &mut c);
        assert_eq!(c[0]["fold"], a[0]["fold"]);
        assert_eq!(c[1]["fold"], b[0]["fold"]);
        assert_eq!(std::fs::read(dir.join("folds.json")).unwrap(), br#"{"crumbledesk":39,"new":39}"#);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
