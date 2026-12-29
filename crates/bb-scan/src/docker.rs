//! What Docker says it could give back. Only asks when Docker is already running.

use bb_rules::Group;
use serde::{Deserialize, Serialize};
use std::{
    process::Command,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct DockerItem {
    pub name: String,
    pub group: Group,
    pub used: u64,
    /// What Docker says is not in use.
    pub frees: u64,
}

pub enum Answer {
    Items(Vec<DockerItem>),
    /// Not installed, or not running. It is never started just to ask.
    NotRunning,
    Silent,
}

pub fn items() -> Answer {
    let ask = |args: &[&str], seconds| bb_platform::run(Command::new("docker").args(args), None, Duration::from_secs(seconds));
    let start = Instant::now();
    // A quick question first, so a Docker that is stuck costs seconds and not the whole limit.
    match ask(&["version", "--format", "{{.Server.Version}}"], 5) {
        Some((0, _)) => {}
        None if start.elapsed() >= Duration::from_secs(5) => return Answer::Silent,
        _ => return Answer::NotRunning,
    }
    match ask(&["system", "df", "--format", "{{json .}}"], 40) {
        Some((0, out)) => Answer::Items(String::from_utf8_lossy(&out).lines().filter_map(parse).filter(|d| d.used > 0).collect()),
        _ => Answer::Silent,
    }
}

fn parse(line: &str) -> Option<DockerItem> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let text = |key: &str| v.get(key).and_then(|x| x.as_str());
    let (name, group) = match text("Type")? {
        "Build Cache" => ("Docker build cache", Group::Rebuild),
        "Images" => ("Docker images", Group::Look),
        "Containers" => ("Docker containers", Group::Look),
        // Volumes hold databases.
        "Local Volumes" => ("Docker volumes", Group::Report),
        _ => return None,
    };
    let frees = if group == Group::Report { 0 } else { bytes(text("Reclaimable")?.split(' ').next()?)? };
    Some(DockerItem { name: name.into(), group, used: bytes(text("Size")?)?, frees })
}

/// Docker writes sizes as `1.234GB`, in thousands.
fn bytes(text: &str) -> Option<u64> {
    let at = text.find(|c: char| c.is_ascii_alphabetic())?;
    let (number, unit) = text.split_at(at);
    let scale = match unit {
        "B" => 1.0,
        "kB" | "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        _ => return None,
    };
    let value = number.parse::<f64>().ok()? * scale;
    (value.is_finite() && value >= 0.0).then_some(value as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_docker_prints() {
        let cache = parse(r#"{"Active":"0","Reclaimable":"2.5GB","Size":"4GB","TotalCount":"31","Type":"Build Cache"}"#).unwrap();
        assert_eq!(cache, DockerItem { name: "Docker build cache".into(), group: Group::Rebuild, used: 4_000_000_000, frees: 2_500_000_000 });
        let images = parse(r#"{"Active":"1","Reclaimable":"512.5MB (40%)","Size":"1.2GB","TotalCount":"3","Type":"Images"}"#).unwrap();
        assert_eq!((images.frees, images.group), (512_500_000, Group::Look));
        assert_eq!(parse(r#"{"Reclaimable":"9GB","Size":"9GB","Type":"Local Volumes"}"#).unwrap().frees, 0);
        for bad in ["", "{}", r#"{"Type":"Images","Size":"?","Reclaimable":"?"}"#] {
            assert_eq!(parse(bad), None);
        }
    }
}
