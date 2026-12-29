//! Everything the screens show about one scan, worked out once and away from the drawing.

use crate::words::short;
use bb_engine::{WORKTREE, bb_store::Kept};
use bb_rules::{Group, RuleSet};
use bb_scan::{Item, Report, Worktree};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Where a row came from in the report.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum From {
    Item(usize),
    Tree(usize),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Fate {
    /// It can be ticked.
    #[default]
    Free,
    /// On the Keep list, or covered by it.
    Kept,
    /// Removed in this session.
    Gone,
    /// In the holding folder since this session.
    Held,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub from: From,
    pub kind: usize,
    pub path: PathBuf,
    /// The Git repo it belongs to. Shared caches have none.
    pub project: Option<PathBuf>,
    pub shown: String,
    pub frees: u64,
    pub files: u64,
    pub changed: Option<u64>,
    /// Someone worked on it lately, so it is not ticked at first.
    pub recent: bool,
    pub fate: Fate,
    pub ticked: bool,
}

#[derive(Clone, Debug)]
pub struct Kind {
    /// Usually one. Rules with the same name are shown as one kind.
    pub rules: Vec<String>,
    pub name: String,
    pub group: Group,
    /// Only the tool that made it can remove it.
    pub tool_only: bool,
    /// What brings it back.
    pub back: String,
    pub rows: Range<usize>,
    pub sum: Sum,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Sum {
    pub all: u64,
    pub all_count: u64,
    pub going: u64,
    pub going_count: u64,
    /// Part of `going` that is held first, so its space comes back later.
    pub held_first: u64,
    pub kept: u64,
    pub kept_count: u64,
    pub gone: u64,
}

impl Sum {
    /// The size to show for it: what goes, or else what could go. When it is all kept, how much that is.
    pub fn shown(&self) -> u64 {
        [self.going, self.left(), self.kept].into_iter().find(|n| *n > 0).unwrap_or(0)
    }

    fn add(&mut self, o: &Self) {
        self.all += o.all;
        self.all_count += o.all_count;
        self.going += o.going;
        self.going_count += o.going_count;
        self.held_first += o.held_first;
        self.kept += o.kept;
        self.kept_count += o.kept_count;
        self.gone += o.gone;
    }

    fn count(&mut self, row: &Row, is_held_first: bool) {
        self.all += row.frees;
        self.all_count += 1;
        match row.fate {
            Fate::Free if row.ticked => {
                self.going += row.frees;
                self.going_count += 1;
                self.held_first += if is_held_first { row.frees } else { 0 };
            }
            Fate::Free => {}
            Fate::Kept => {
                self.kept += row.frees;
                self.kept_count += 1;
            }
            Fate::Gone | Fate::Held => self.gone += row.frees,
        }
    }

    /// Neither kept nor gone.
    pub fn left(&self) -> u64 {
        self.all.saturating_sub(self.kept + self.gone)
    }
}

/// What a person chose, which decides what is ticked at first.
#[derive(Clone, Debug, Default)]
pub struct Wishes {
    pub keeps: Vec<Kept>,
    pub ask: Vec<String>,
    pub unused_days: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Model {
    pub report: Arc<Report>,
    pub rows: Vec<Row>,
    pub kinds: Vec<Kind>,
    pub sum: Sum,
}

fn order(group: Group) -> u8 {
    match group {
        Group::Rebuild => 0,
        Group::Download => 1,
        Group::Look => 2,
        Group::Report => 3,
    }
}

/// Finds the repo around a folder, and looks at each folder only once.
struct Repos<'a> {
    home: &'a Path,
    known: HashMap<PathBuf, Option<PathBuf>>,
}

impl Repos<'_> {
    fn around(&mut self, path: &Path) -> Option<PathBuf> {
        let (mut seen, mut found) = (vec![], None);
        for folder in path.ancestors().skip(1).take_while(|a| *a != self.home && a.parent().is_some()) {
            if let Some(known) = self.known.get(folder) {
                found = known.clone();
                break;
            }
            seen.push(folder.to_owned());
            if folder.join(".git").exists() {
                found = Some(folder.to_owned());
                break;
            }
        }
        self.known.extend(seen.into_iter().map(|folder| (folder, found.clone())));
        found
    }
}

/// Rows that belong together: one project, or everything that no project owns.
#[derive(Clone, Debug, Default)]
pub struct Bundle {
    pub project: Option<PathBuf>,
    pub name: String,
    pub rows: Vec<usize>,
}

impl Model {
    /// This looks at the disk, so it runs away from the drawing.
    pub fn new(report: Arc<Report>, rules: &RuleSet, wishes: &Wishes, home: &Path) -> Self {
        let exists = |p: &Path| p.symlink_metadata().is_ok();
        let known: HashMap<&str, &bb_rules::Rule> = rules.rules().iter().map(|r| (r.id.as_str(), r)).collect();
        let mut kinds: Vec<Kind> = vec![];
        let mut places: HashMap<(String, bool), usize> = HashMap::new();
        let mut rows = vec![];
        let mut repos = Repos { home, known: HashMap::new() };
        let mut kind_of = |new: Kind| {
            let at = *places.entry((new.name.clone(), new.tool_only)).or_insert(kinds.len());
            match kinds.get_mut(at) {
                Some(old) => old.rules.extend(new.rules.into_iter().filter(|r| !old.rules.contains(r)).collect::<Vec<_>>()),
                None => kinds.push(new),
            }
            at
        };
        for (i, item) in report.items.iter().enumerate().filter(|(_, i)| exists(&i.path)) {
            let kind = kind_of(Kind {
                rules: vec![item.rule.clone()],
                name: item.name.clone(),
                group: item.group,
                tool_only: item.group == Group::Report || known.get(item.rule.as_str()).is_none_or(|r| r.tool_only),
                back: item.restore.clone(),
                rows: 0..0,
                sum: Sum::default(),
            });
            let kept = bb_engine::is_item_kept(&wishes.keeps, item);
            rows.push(Row {
                from: From::Item(i),
                kind,
                path: item.path.clone(),
                project: repos.around(&item.path),
                shown: short(&item.path, home),
                frees: item.size.frees,
                files: item.size.files,
                changed: item.size.changed,
                recent: bb_engine::used_recently(&item.path, item.size.changed, home, wishes.unused_days).is_some(),
                fate: if kept { Fate::Kept } else { Fate::Free },
                ticked: false,
            });
        }
        for (i, tree) in report.worktrees.iter().enumerate().filter(|(_, t)| t.finished && !t.missing && exists(&t.path)) {
            let kind = kind_of(Kind {
                rules: vec![WORKTREE.into()],
                name: "Finished Git worktrees".into(),
                group: Group::Look,
                tool_only: false,
                back: "git worktree add".into(),
                rows: 0..0,
                sum: Sum::default(),
            });
            rows.push(Row {
                from: From::Tree(i),
                kind,
                path: tree.path.clone(),
                project: Some(tree.repo.clone()),
                shown: short(&tree.path, home),
                frees: tree.size.frees,
                files: tree.size.files,
                changed: tree.size.changed,
                recent: false,
                fate: if bb_engine::is_worktree_kept(&wishes.keeps, tree) { Fate::Kept } else { Fate::Free },
                ticked: false,
            });
        }
        // Largest first: groups in a fixed order, kinds in a group, then rows in a kind.
        for row in &rows {
            if let Some(kind) = kinds.get_mut(row.kind) {
                kind.sum.all += row.frees;
            }
        }
        let mut by_size: Vec<usize> = (0..kinds.len()).collect();
        by_size.sort_by_key(|i| kinds.get(*i).map(|k| (order(k.group), std::cmp::Reverse(k.sum.all), k.name.clone())));
        let mut place = vec![0; kinds.len()];
        for (new, old) in by_size.iter().enumerate() {
            place.iter_mut().skip(*old).take(1).for_each(|p| *p = new);
        }
        let mut sorted: Vec<Kind> = by_size.iter().filter_map(|i| kinds.get(*i).cloned()).collect();
        for row in &mut rows {
            row.kind = place.get(row.kind).copied().unwrap_or(0);
        }
        rows.sort_by(|a, b| (a.kind, b.frees, &a.path).cmp(&(b.kind, a.frees, &b.path)));
        for (i, row) in rows.iter_mut().enumerate() {
            let Some(kind) = sorted.get_mut(row.kind) else { continue };
            if kind.rows.is_empty() {
                kind.rows = i..i;
            }
            kind.rows.end = i + 1;
            let by_itself = matches!(kind.group, Group::Rebuild | Group::Download) && !kind.tool_only && !kind.rules.iter().any(|r| wishes.ask.contains(r));
            row.ticked = by_itself && row.fate == Fate::Free && !row.recent;
        }
        let mut model = Self { report, rows, kinds: sorted, sum: Sum::default() };
        model.add_up();
        model
    }

    /// Count again after ticks or fates changed.
    pub fn add_up(&mut self) {
        self.sum = Sum::default();
        for kind in &mut self.kinds {
            let mut sum = Sum::default();
            for row in self.rows.get(kind.rows.clone()).unwrap_or_default() {
                sum.count(row, kind.group == Group::Look);
            }
            kind.sum = sum;
            self.sum.add(&sum);
        }
    }

    /// Everything on the list by project, the largest first. What they share comes last.
    pub fn bundles(&self) -> Vec<Bundle> {
        let mut found: HashMap<Option<&Path>, (u64, Vec<usize>)> = HashMap::new();
        for (i, row) in self.rows.iter().enumerate() {
            let one = found.entry(row.project.as_deref()).or_default();
            one.0 += row.frees;
            one.1.push(i);
        }
        let mut all: Vec<_> = found.into_iter().collect();
        all.sort_by(|a, b| (a.0.is_none(), b.1.0, a.0).cmp(&(b.0.is_none(), a.1.0, b.0)));
        let name = |p: &Path| p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned();
        let bundle = |(project, (_, mut rows)): (Option<&Path>, (u64, Vec<usize>))| {
            rows.sort_by_key(|r| std::cmp::Reverse(self.rows.get(*r).map_or(0, |r| r.frees)));
            Bundle { project: project.map(Path::to_owned), name: project.map_or("Shared by every project".into(), name), rows }
        };
        all.into_iter().map(bundle).collect()
    }

    /// What some rows add up to.
    pub fn sum_of(&self, rows: &[usize]) -> Sum {
        let mut sum = Sum::default();
        for row in rows.iter().filter_map(|r| self.rows.get(*r)) {
            sum.count(row, self.kinds.get(row.kind).is_some_and(|k| k.group == Group::Look));
        }
        sum
    }

    pub fn can_tick(&self, row: usize) -> bool {
        self.rows.get(row).is_some_and(|r| r.fate == Fate::Free && self.kinds.get(r.kind).is_some_and(|k| !k.tool_only))
    }

    pub fn tick(&mut self, row: usize, on: bool) {
        if self.can_tick(row) {
            self.rows.iter_mut().skip(row).take(1).for_each(|r| r.ticked = on);
            self.add_up();
        }
    }

    /// Tick everything of a kind, or untick it if anything was ticked.
    pub fn flip_kind(&mut self, kind: usize) {
        let rows: Vec<usize> = self.kinds.get(kind).map(|k| k.rows.clone().collect()).unwrap_or_default();
        self.flip_rows(&rows);
    }

    /// The same for a project. What needs a look is ticked only if there is nothing else, so nobody
    /// removes a worktree or an AI model without having seen it.
    pub fn flip_project(&mut self, rows: &[usize]) {
        let is_ticked = |r: &usize| self.rows.get(*r).is_some_and(|r| r.ticked && r.fate == Fate::Free);
        let is_easy = |r: &&usize| self.can_tick(**r) && self.rows.get(**r).and_then(|r| self.kinds.get(r.kind)).is_some_and(|k| k.group != Group::Look);
        let easy: Vec<usize> = rows.iter().filter(is_easy).copied().collect();
        if easy.is_empty() || rows.iter().any(is_ticked) { self.flip_rows(rows) } else { self.flip_rows(&easy) }
    }

    pub fn flip_rows(&mut self, rows: &[usize]) {
        let on = !rows.iter().any(|r| self.rows.get(*r).is_some_and(|r| r.ticked && r.fate == Fate::Free));
        for row in rows.iter().copied() {
            if self.can_tick(row) {
                self.rows.iter_mut().skip(row).take(1).for_each(|r| r.ticked = on);
            }
        }
        self.add_up();
    }

    /// Take over the ticks a person set before the data changed.
    pub fn keep_ticks(&mut self, old: &Self) {
        let before: HashMap<&Path, bool> = old.rows.iter().filter(|r| r.fate == Fate::Free).map(|r| (r.path.as_path(), r.ticked)).collect();
        for row in self.rows.iter_mut().filter(|r| r.fate == Fate::Free) {
            if let Some(ticked) = before.get(row.path.as_path()) {
                row.ticked = *ticked;
            }
        }
        self.add_up();
    }

    pub fn set_fate(&mut self, paths: &HashMap<PathBuf, Fate>) {
        for row in &mut self.rows {
            if let Some(fate) = paths.get(&row.path) {
                row.fate = *fate;
            }
        }
        self.add_up();
    }

    /// What is ticked, exactly as the scan described it.
    pub fn going(&self) -> (Vec<Item>, Vec<Worktree>) {
        let (mut items, mut trees) = (vec![], vec![]);
        for row in self.rows.iter().filter(|r| r.ticked && r.fate == Fate::Free) {
            match row.from {
                From::Item(i) => items.extend(self.report.items.get(i).cloned()),
                From::Tree(i) => trees.extend(self.report.worktrees.get(i).cloned()),
            }
        }
        (items, trees)
    }

    /// Rows whose path, project or kind contains the text.
    pub fn search(&self, text: &str) -> Option<HashSet<usize>> {
        let text = text.trim().to_lowercase();
        if text.is_empty() {
            return None;
        }
        let kinds: Vec<bool> = self.kinds.iter().map(|k| k.name.to_lowercase().contains(&text)).collect();
        let hit = |r: &Row| kinds.get(r.kind) == Some(&true) || r.shown.to_lowercase().contains(&text);
        Some(self.rows.iter().enumerate().filter(|(_, r)| hit(r)).map(|(i, _)| i).collect())
    }
}

/// The three groups, in words that follow an amount.
pub fn group_names() -> [&'static str; 3] {
    ["rebuilds itself", "downloads again", "looked at first"]
}

/// One block of the map.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cell {
    /// The kind, and whether it is ticked.
    Kind(usize, bool),
    Gone(usize),
    Kept,
    Stay,
    Free,
}

/// The disk as blocks, and how many bytes one stands for. There are always as many as asked for, so
/// the map has no ragged edge, and together they are always the whole disk.
pub fn cells(model: &Model, free: u64, total: u64, blocks: usize) -> (Vec<Cell>, u64) {
    let count = blocks.max(1);
    let unit = (total / count as u64).max(1);
    let mut cells = vec![];
    let mut push = |cell: Cell, bytes: u64| cells.extend(std::iter::repeat_n(cell, ((bytes + unit / 2) / unit) as usize));
    for (i, kind) in model.kinds.iter().enumerate().filter(|(_, k)| k.group != Group::Report) {
        push(Cell::Kind(i, true), kind.sum.going);
        push(Cell::Kind(i, false), kind.sum.left().saturating_sub(kind.sum.going));
        push(Cell::Gone(i), kind.sum.gone);
    }
    push(Cell::Kept, model.sum.kept);
    let empty = (((free + unit / 2) / unit) as usize).min(count);
    cells.truncate(count - empty);
    cells.resize(count - empty, Cell::Stay);
    cells.resize(count, Cell::Free);
    (cells, unit)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use bb_engine::bb_store::{Keep, Until, now};
    use bb_scan::Size;
    use std::fs;

    const GB: u64 = 1_000_000_000;

    pub fn item(rule: &str, group: Group, path: PathBuf, gb: u64, days: u64) -> Item {
        fs::create_dir_all(&path).unwrap();
        let size = Size { used: gb * GB, frees: gb * GB, files: 10, changed: Some(now() - days * 86400), ..Size::default() };
        Item { rule: rule.into(), name: rule.into(), group, path, size, evidence: vec![], notes: vec![], restore: "again".into() }
    }

    fn model(home: &Path, wishes: &Wishes) -> Model {
        let at = |p: &str| home.join(p);
        let items = vec![
            item("node-modules", Group::Download, at("b/node_modules"), 9, 90),
            item("rust-target", Group::Rebuild, at("a/target"), 3, 90),
            item("rust-target", Group::Rebuild, at("b/target"), 5, 90),
            item("rust-target", Group::Rebuild, at("c/target"), 1, 2),
            item("ollama-models", Group::Look, at("models"), 7, 90),
            Item { path: at("was/never/there"), ..item("rust-target", Group::Rebuild, at("d/target"), 100, 90) },
        ];
        Model::new(Arc::new(Report { items, ..Report::default() }), &RuleSet::built_in().unwrap(), wishes, home)
    }

    #[test]
    fn rows_are_grouped_sorted_and_ticked() {
        let temp = tempfile::tempdir().unwrap();
        let mut m = model(temp.path(), &Wishes { unused_days: 14, ..Wishes::default() });
        assert_eq!(
            m.kinds.iter().map(|k| (k.name.as_str(), k.rows.clone())).collect::<Vec<_>>(),
            [("rust-target", 0..3), ("node-modules", 3..4), ("ollama-models", 4..5)]
        );
        assert_eq!(m.rows.iter().map(|r| r.frees / GB).collect::<Vec<_>>(), [5, 3, 1, 9, 7]);
        // Not the one from two days ago, and never what needs a look.
        assert_eq!(m.rows.iter().map(|r| r.ticked).collect::<Vec<_>>(), [true, true, false, true, false]);
        assert_eq!((m.sum.going, m.sum.going_count, m.sum.held_first), (17 * GB, 3, 0));
        m.tick(4, true);
        assert_eq!((m.sum.going, m.sum.held_first), (24 * GB, 7 * GB));
        m.flip_kind(0);
        assert_eq!(m.kinds[0].sum.going, 0);
        m.flip_kind(0);
        assert_eq!(m.kinds[0].sum.going, 9 * GB);
        assert_eq!(m.going().0.len(), 5);
        assert_eq!(m.search("A/TARGET").unwrap(), HashSet::from([0, 1, 2]).into_iter().filter(|i| m.rows[*i].shown.contains("a/target")).collect());
        assert_eq!(m.search("ollama-models").unwrap(), HashSet::from([4]));
        assert!(m.search("  ").is_none());
    }

    #[test]
    fn rows_come_together_by_project() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        for repo in ["a", "b"] {
            fs::create_dir_all(home.join(repo).join(".git")).unwrap();
        }
        let mut m = model(home, &Wishes::default());
        let seen = |m: &Model| m.bundles().iter().map(|b| (b.name.clone(), m.sum_of(&b.rows).all / GB, m.sum_of(&b.rows).going / GB)).collect::<Vec<_>>();
        // `c` is no repo, and the models belong to nobody.
        assert_eq!(seen(&m), [("b".into(), 14, 14), ("a".into(), 3, 3), ("Shared by every project".into(), 8, 1)]);
        let b = m.bundles().remove(0);
        assert_eq!(b.rows.iter().map(|r| m.rows[*r].frees / GB).collect::<Vec<_>>(), [9, 5]);
        m.flip_rows(&b.rows);
        assert_eq!(seen(&m)[0], ("b".into(), 14, 0));
        m.tick(b.rows[1], true);
        m.flip_rows(&b.rows);
        assert_eq!(seen(&m)[0].2, 0, "anything ticked is unticked first");
        m.flip_rows(&b.rows);
        assert_eq!(seen(&m)[0].2, 14);
        // The models at the end need a look, so the rest is ticked without them.
        let shared = m.bundles().remove(2).rows;
        m.flip_project(&shared);
        assert_eq!(seen(&m)[2].2, 0);
        m.flip_project(&shared);
        assert_eq!(seen(&m)[2].2, 1);
        let models: Vec<usize> = shared.into_iter().filter(|r| m.rows[*r].path.ends_with("models")).collect();
        m.flip_project(&models);
        assert_eq!(seen(&m)[2].2, 8, "with nothing else to tick, a person means these");
    }

    #[test]
    fn what_is_kept_can_never_be_ticked() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let keeps = vec![Kept { keep: Keep::Path(home.join("b")), added: now(), until: Until::Forever }];
        let mut m = model(home, &Wishes { keeps, ask: vec!["rust-target".into()], unused_days: 0 });
        assert_eq!((m.sum.kept, m.sum.kept_count, m.sum.going), (14 * GB, 2, 0));
        for row in 0..m.rows.len() + 3 {
            m.tick(row, true);
        }
        for kind in 0..m.kinds.len() + 3 {
            m.flip_kind(kind);
            m.flip_kind(kind);
        }
        assert!(m.going().0.iter().all(|i| !i.path.starts_with(home.join("b"))));
        assert_eq!(m.sum.going, 11 * GB);
    }

    #[test]
    fn ticks_survive_a_new_scan() {
        let temp = tempfile::tempdir().unwrap();
        let wishes = Wishes { unused_days: 14, ..Wishes::default() };
        let mut old = model(temp.path(), &wishes);
        old.tick(0, false);
        old.tick(4, true);
        let mut new = model(temp.path(), &wishes);
        new.keep_ticks(&old);
        assert_eq!(new.rows.iter().map(|r| r.ticked).collect::<Vec<_>>(), [false, true, false, true, true]);
        new.set_fate(&HashMap::from([(new.rows[1].path.clone(), Fate::Gone), (new.rows[4].path.clone(), Fate::Held)]));
        assert_eq!((new.sum.going, new.sum.gone), (9 * GB, 10 * GB));
        assert_eq!(new.going().0.len(), 1);
    }

    #[test]
    fn blocks_always_add_up_to_the_disk() {
        let temp = tempfile::tempdir().unwrap();
        let m = model(temp.path(), &Wishes::default());
        for (free, total) in [(31, 512), (0, 494), (494, 494), (900, 494), (5, 8), (100, 4000), (0, 1)] {
            let (cells, unit) = cells(&m, free * GB, total * GB, 512);
            assert_eq!(cells.len(), 512, "{free} {total}");
            assert!((total * GB).abs_diff(unit * 512) < 512);
            assert!(cells.iter().filter(|c| **c == Cell::Free).count() as u64 * unit <= free * GB + unit);
        }
        let (cells, unit) = cells(&m, 31 * GB, 512 * GB, 512);
        assert_eq!((unit, cells.iter().filter(|c| matches!(c, Cell::Kind(0, true))).count()), (GB, 9));
        assert_eq!(super::cells(&Model::default(), 0, 0, 512).0.len(), 512);
    }

    #[test]
    fn a_hundred_thousand_rows_are_quick() {
        let temp = tempfile::tempdir().unwrap();
        let base = item("rust-target", Group::Rebuild, temp.path().join("target"), 1, 90);
        let items: Vec<Item> = (0..100_000).map(|_| base.clone()).collect();
        let mut m = Model::new(Arc::new(Report { items, ..Report::default() }), &RuleSet::built_in().unwrap(), &Wishes::default(), temp.path());
        let start = std::time::Instant::now();
        m.tick(50_000, false);
        m.flip_kind(0);
        assert_eq!(m.search("target").unwrap().len(), 100_000);
        assert!(start.elapsed().as_millis() < 1500, "{:?}", start.elapsed());
    }
}
