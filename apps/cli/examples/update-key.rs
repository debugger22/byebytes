//! The key that signs a release's list of files, so that a copy of Byebytes can prove where an
//! update is from. docs/releasing.md says when each of these is used.
//!
//!     update-key new <file>          make a key: the secret half goes into the file, the public half is printed
//!     update-key sign <list>         sign with the secret half in UPDATE_KEY, and write <list>.minisig
//!     update-key check <keys> <list> prove <list>.minisig with one of the public halves in a file
#![allow(clippy::print_stdout)]

use std::{fs, io::Cursor, process::ExitCode};

fn run(args: &[String]) -> Result<(), String> {
    let text = |e: minisign::PError| e.to_string();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["new", file] => {
            // Ed25519, which every version of minisign can check.
            let pair = minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519).map_err(text)?;
            let secret = pair.sk.to_box(Some("the secret half of the key that signs Byebytes releases")).map_err(text)?.into_string();
            let mut how = fs::OpenOptions::new();
            how.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut how, 0o600);
            let mut to = how.open(file).map_err(|e| format!("{file}: {e}"))?;
            std::io::Write::write_all(&mut to, secret.as_bytes()).map_err(|e| format!("{file}: {e}"))?;
            println!("{}", pair.pk.to_base64());
            Ok(())
        }
        ["sign", list] => {
            let secret = std::env::var("UPDATE_KEY").map_err(|_| "UPDATE_KEY is not set")?;
            let key = minisign::SecretKeyBox::from_string(&secret).and_then(minisign::SecretKeyBox::into_unencrypted_secret_key).map_err(text)?;
            let name = std::path::Path::new(list).file_name().and_then(|n| n.to_str()).unwrap_or_default();
            let signature = minisign::sign(None, &key, Cursor::new(fs::read(list).map_err(|e| format!("{list}: {e}"))?), Some(name), None).map_err(text)?;
            fs::write(format!("{list}.minisig"), signature.into_string()).map_err(|e| e.to_string())
        }
        ["check", keys, list] => {
            // The same way the program checks it.
            let signature =
                minisign_verify::Signature::decode(&fs::read_to_string(format!("{list}.minisig")).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            let bytes = fs::read(list).map_err(|e| e.to_string())?;
            let keys = fs::read_to_string(keys).map_err(|e| format!("{keys}: {e}"))?;
            let mut keys = keys.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
            let fits = |key: &str| minisign_verify::PublicKey::from_base64(key).is_ok_and(|key| key.verify(&bytes, &signature, false).is_ok());
            if keys.any(fits) { Ok(()) } else { Err(format!("{list} is not signed by a key in the file")) }
        }
        _ => Err("use: update-key new <file> | sign <list> | check <keys> <list>".into()),
    }
}

fn main() -> ExitCode {
    match run(&std::env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("update-key: {why}");
            ExitCode::FAILURE
        }
    }
}
