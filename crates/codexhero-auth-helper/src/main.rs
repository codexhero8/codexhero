#![forbid(unsafe_code)]

use codexhero_core::{SystemCredentialStore, ports::SecureCredentialStore};
use std::io::{self, Write};

#[tokio::main]
async fn main() {
    if std::env::args_os().len() != 1 {
        fail("CH_AUTH_ARGS");
    }
    let store = SystemCredentialStore::default();
    match store.read_for_helper().await {
        Ok(secret) => {
            if io::stdout()
                .write_all(secret.expose())
                .and_then(|_| io::stdout().flush())
                .is_err()
            {
                fail("CH_AUTH_STDOUT");
            }
        }
        Err(_) => fail("CH_AUTH_UNAVAILABLE"),
    }
}

fn fail(code: &str) -> ! {
    let _ = writeln!(io::stderr(), "{code}");
    std::process::exit(1)
}
