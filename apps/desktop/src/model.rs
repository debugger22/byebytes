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

impl Model {
    /// This looks at the disk, so it runs away from the drawing.
    pub fn new(report: Arc<Report>, rules: &RuleSet, wishes: &Wishes, home: &Path) -> Self {
        let exists = |p: &Path| p.symlink_metadata().is_ok();
        let known: HashMap<&str, &bb_rules::Rule> = rules.rules().iter().map(|r| (r.id.as_str(), r)).collect();
        let mut kinds: Vec<Kind> = vec![];
        let mut places: HashMap<(String, bool), usize> = HashMap::new();
        let mut rows = vec![];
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
                sum.all += row.frees;
                sum.all_count += 1;
                match row.fate {
                    Fate::Free if row.ticked => {
                        sum.going += row.frees;
                        sum.going_count += 1;
                        sum.held_first += if kind.group == Group::Look { row.frees } else { 0 };
                    }
                    Fate::Free => {}
                    Fate::Kept => {
                        sum.kept += row.frees;
                        sum.kept_count += 1;
                    }
                    Fate::Gone | Fate::Held => sum.gone += row.frees,
                }
            }
            kind.sum = sum;
            self.sum.add(&sum);
        }
    }

    fn can_tick(&self, row: usize) -> bool {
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
        let Some((rows, on)) = self.kinds.get(kind).map(|k| (k.rows.clone(), k.sum.going_count == 0)) else { return };
        for row in rows {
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

/// How much one block stands for, in bytes: a round number that fits the disk in `blocks`.
pub fn block_size(total: u64, blocks: usize) -> u64 {
    const GB: u64 = 1_000_000_000;
    let least = total / (blocks as u64).max(1);
    let nice = [GB / 10, GB / 5, GB / 4, GB / 2, GB, 2 * GB, 4 * GB, 5 * GB, 8 * GB, 10 * GB, 16 * GB, 20 * GB, 40 * GB, 50 * GB, 100 * GB];
    nice.into_iter().find(|n| *n >= least).unwrap_or(least + 1)
}

/// The disk as blocks. Everything with a size worth a block gets one, and the rest is shared out by
/// size, so the blocks always add up to the disk.
pub fn cells(model: &Model, free: u64, total: u64, blocks: usize) -> (Vec<Cell>, u64) {
    let unit = block_size(total, blocks);
    let count = ((total / unit) as usize).clamp(1, blocks);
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
            assert!(cells.len() <= 512 && !cells.is_empty(), "{free} {total}");
            assert_eq!(cells.len(), ((total * GB) / unit) as usize);
            assert!(cells.iter().filter(|c| **c == Cell::Free).count() as u64 * unit <= free * GB + unit);
        }
        let (cells, unit) = cells(&m, 31 * GB, 512 * GB, 512);
        assert_eq!((unit, cells.iter().filter(|c| matches!(c, Cell::Kind(0, true))).count()), (GB, 9));
        assert_eq!(super::cells(&Model::default(), 0, 0, 512).0.len(), 1);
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
