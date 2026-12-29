//! An update never starts cleaning something new by itself.

use bb_rules::{Reach, RuleSet};
use bb_store::{Met, Store};

/// Compare the rules of this version with those that were here before. The ones that are new, or go
/// further than they did, wait until someone allows them. Call this before reading the settings.
pub fn meet(store: &Store, rules: &RuleSet) -> bb_store::Result<()> {
    let before = store.met()?;
    let mut changed = vec![];
    for rule in rules.rules() {
        let reach = Reach::of(rule, bb_platform::SYSTEM);
        let Ok(text) = serde_json::to_string(&reach) else { continue };
        let old = before.get(&rule.id);
        if old == Some(&text) {
            continue;
        }
        let old: Option<Reach> = old.and_then(|t| serde_json::from_str(t).ok());
        // The first time, nobody has chosen a schedule yet, and everything is new.
        let waits = !before.is_empty() && old.map_or(reach.goes_by_itself(), |old| reach.goes_further_than(&old));
        changed.push(Met { rule: rule.id.clone(), reach: text, waits });
    }
    if changed.is_empty() { Ok(()) } else { store.meet(&changed) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(target: &str, more: &str) -> RuleSet {
        let rule = |id: &str, folder: &str| {
            format!("[[rule]]\nid = \"{id}\"\nname = \"x\"\ngroup = \"rebuild\"\nfolder = [{folder}]\nbeside = [\"x\"]\ncontains = [\"y\"]\nrestore = \"x\"\n")
        };
        let more = if more.is_empty() { String::new() } else { rule(more, "\"other\"") };
        RuleSet::parse(&(rule("target", target) + &more)).unwrap()
    }

    #[test]
    fn an_update_cleans_nothing_new_by_itself() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(&temp.path().join("history.db")).unwrap();
        meet(&store, &rules("\"target\"", "")).unwrap();
        assert!(store.waiting().unwrap().is_empty(), "nothing waits on a new computer");
        meet(&store, &rules("\"target\"", "")).unwrap();
        assert!(store.waiting().unwrap().is_empty());
        meet(&store, &rules("\"target\", \"out\"", "new")).unwrap();
        assert_eq!(store.waiting().unwrap(), ["new", "target"]);
        store.stop_waiting(&["target".into()]).unwrap();
        meet(&store, &rules("\"target\", \"out\"", "new")).unwrap();
        assert_eq!(store.waiting().unwrap(), ["new"]);
        // An older version comes back, and then the newer one again.
        meet(&store, &rules("\"target\"", "")).unwrap();
        meet(&store, &rules("\"target\", \"out\"", "new")).unwrap();
        assert_eq!(store.waiting().unwrap(), ["new", "target"]);
    }
}
