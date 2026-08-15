use codexhero_core::{
    ConfigTransaction, NativeCodexEnvironment, NativeConfigFilesystem, ports::CodexEnvironment,
};
use semver::Version;
use std::{env, fs, path::PathBuf};

#[tokio::test]
#[ignore = "requires CODEXHERO_REAL_CODEX pointing to an installed Codex executable"]
async fn real_codex_reads_codexhero_deepseek_catalog_from_isolated_home() {
    let executable = PathBuf::from(
        env::var_os("CODEXHERO_REAL_CODEX")
            .expect("set CODEXHERO_REAL_CODEX to the installed Codex executable"),
    );
    assert!(executable.is_file(), "real Codex executable is missing");

    let temporary = tempfile::tempdir().expect("temporary test root");
    let codex_home = temporary.path().join("codex-home");
    let data_dir = temporary.path().join("codexhero-data");
    fs::create_dir_all(&codex_home).expect("isolated CODEX_HOME");
    fs::create_dir_all(&data_dir).expect("isolated codexhero data directory");
    let helper = temporary.path().join("never-executed-auth-helper");
    fs::write(&helper, b"not executed by codex debug models").expect("dummy helper file");

    let transaction =
        ConfigTransaction::new(NativeConfigFilesystem::new(codex_home.clone(), data_dir));
    transaction
        .apply(&helper)
        .expect("codexhero DeepSeek configuration should apply in isolation");

    let environment = NativeCodexEnvironment::new(codex_home);
    let installation = environment
        .detect()
        .await
        .expect("installed Codex should be detectable");
    assert!(
        installation.version >= Version::new(0, 144, 0),
        "installed Codex is below the product minimum"
    );

    let evidence = environment
        .verify_loaded(&executable)
        .await
        .expect("real Codex should read the generated DeepSeek model catalog");
    assert_eq!(evidence.provider, "deepseek");
    assert_eq!(evidence.model, "deepseek-v4-flash");
    assert!(evidence.catalog_loaded);
}
