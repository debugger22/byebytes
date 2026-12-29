//! Fills a folder with a made-up computer, to try every program without touching anything real.
//!
//!     cargo run -p byebytes-app --example made_up -- /tmp/try
//!     HOME=/tmp/try/home BYEBYTES_DATA=/tmp/try/data target/debug/byebytes-app
#![allow(clippy::unwrap_used)]

#[path = "../tests/common/mod.rs"]
mod common;

fn main() {
    let at = std::env::args().nth(1).unwrap();
    std::fs::create_dir_all(&at).unwrap();
    let env = common::made_up_computer(&std::path::absolute(at).unwrap(), true);
    println!("HOME={} BYEBYTES_DATA={}", env.home.display(), env.data.display());
}
