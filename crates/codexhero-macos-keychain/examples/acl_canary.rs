#[cfg(target_os = "macos")]
use codexhero_macos_keychain::{delete, put};
#[cfg(target_os = "macos")]
use std::path::PathBuf;

#[cfg(target_os = "macos")]
const SERVICE: &str = "com.codexhero.desktop.deepseek";
#[cfg(target_os = "macos")]
const ACCOUNT: &str = "api-key";
#[cfg(target_os = "macos")]
const VALUE: &[u8] = b"codexhero-macos-acl-canary-v1-nonsecret";

#[cfg(target_os = "macos")]
fn main() {
    let mut args = std::env::args_os().skip(1);
    match args.next().as_deref() {
        Some(command) if command == "install" => {
            let helper = PathBuf::from(args.next().expect("helper path is required"));
            assert!(args.next().is_none(), "unexpected argument");
            put(SERVICE, ACCOUNT, VALUE, &helper).expect("install canary");
        }
        Some(command) if command == "delete" => {
            assert!(args.next().is_none(), "unexpected argument");
            delete(SERVICE, ACCOUNT).expect("delete canary");
        }
        _ => panic!("usage: acl_canary <install HELPER|delete>"),
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {}
