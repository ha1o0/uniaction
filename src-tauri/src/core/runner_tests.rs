use super::runner::*;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use tokio::sync::watch;

fn sample_config(work: &Path, archive: &Path, repo: &str, recipe: RecipeSpec) -> RunnerConfig {
    let mut recipes = BTreeMap::new();
    recipes.insert("sample".into(), recipe);
    RunnerConfig {
        url: "http://127.0.0.1:19421".into(),
        allow_lan_http: false,
        work_root: work.to_string_lossy().into_owned(),
        archive_root: archive.to_string_lossy().into_owned(),
        upload_artifacts: true,
        git_transport: "https".into(),
        allowed_repositories: vec![repo.into()],
        recipes,
    }
}

fn init_local_git_repo(dir: &Path) -> (String, String) {
    std::fs::create_dir_all(dir).unwrap();
    let run = |args: &[&str]| {
        let out = Command::new("git").args(args).current_dir(dir).output().unwrap();
        assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    run(&["init", "-b", "main"]);
    run(&["config", "user.email", "test@example.test"]);
    run(&["config", "user.name", "Test"]);
    std::fs::write(dir.join("hello.txt"), "uniaction-phase2").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "initial"]);
    let sha = run(&["rev-parse", "HEAD"]);
    (format!("file://{}", dir.display()), sha)
}

#[test]
fn runner_url_and_config_validation() {
    assert!(validate_control_url("https://ci.example.com", false).is_ok());
    assert!(validate_control_url("http://127.0.0.1:8080", false).is_ok());
    assert!(validate_control_url("http://192.168.1.50:8080", false).is_err());
    assert!(validate_control_url("http://192.168.1.50:8080", true).is_ok());
    assert!(validate_control_url("http://100.88.1.2:8080", true).is_ok());
    assert!(validate_control_url("http://8.8.8.8:8080", true).is_err());
    assert!(validate_control_url("https://user:pass@ci.example.com", true).is_err());

    assert!(validate_artifact_pattern("dist/*.zip").is_ok());
    assert!(validate_artifact_pattern("../escape.zip").is_err());
    assert!(validate_artifact_pattern("/tmp/abs.zip").is_err());
    assert!(validate_artifact_pattern("\\tmp\\abs.zip").is_err());
    assert!(validate_artifact_pattern("C:\\abs.zip").is_err());
    assert!(validate_artifact_pattern("C:/abs.zip").is_err());

    let dir = tempfile::tempdir().unwrap();
    let cfg = sample_config(
        dir.path(),
        &dir.path().join("nested-archive"),
        "acme/demo",
        RecipeSpec {
            accepts_dependencies: false,
            steps: vec![vec!["echo".into(), "ok".into()]],
            artifacts: vec!["out/*".into()],
        },
    );
    assert!(validate_runner_config(&cfg).is_err());
}

#[test]
fn render_arg_handles_placeholders_and_escaped_braces() {
    let mut vars = BTreeMap::new();
    vars.insert("version", "1.2.3".to_string());
    assert_eq!(render_arg("v{version}-{{raw}}", &vars).unwrap(), "v1.2.3-{raw}");
    assert!(render_arg("{unknown}", &vars).is_err());
    assert!(render_arg("{unclosed", &vars).is_err());
}

#[tokio::test]
async fn isolated_checkout_archives_artifacts_redacts_secrets_and_verifies_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let repo_dir = dir.path().join("repo");
    let (clone_url, sha) = init_local_git_repo(&repo_dir);
    let work = dir.path().join("work");
    let archive = dir.path().join("archive");

    // Prepare a frozen dependency file.
    let dep_file = dir.path().join("dep.bin");
    std::fs::write(&dep_file, b"native-lib-bytes").unwrap();
    let (dep_size, dep_sha) = hash_file_sync(&dep_file).unwrap();

    #[cfg(not(windows))]
    let step = vec![
        "sh".into(),
        "-c".into(),
        "mkdir -p out && cp hello.txt out/pkg.txt && echo token=super-secret-value-12345 && printf '[{{\"id\":\"dep-1\",\"sha256\":\"%s\"}}]' \"$DEP_SHA\" > \"$UNIACTION_BUILD_DEPENDENCY_RECEIPT\"".into(),
    ];
    #[cfg(windows)]
    let step = vec![
        "cmd".into(),
        "/C".into(),
        "mkdir out & copy hello.txt out\\pkg.txt & echo token=super-secret-value-12345".into(),
    ];

    let cfg = sample_config(
        &work,
        &archive,
        "acme/demo",
        RecipeSpec {
            accepts_dependencies: true,
            steps: vec![step],
            artifacts: vec!["out/*".into()],
        },
    );

    let spec = AttemptSpec {
        run_id: "run-1".into(),
        job_id: "job-1".into(),
        attempt: 1,
        repository: "acme/demo".into(),
        clone_url: Some(clone_url.clone()),
        source_sha: sha.clone(),
        version: "1.2.3".into(),
        build_number: "42".into(),
        platform: current_platform().into(),
        recipe_key: "sample".into(),
        tag: "builds/app/1.2.3-42/run-1/test".into(),
        dependencies: vec![DependencyInput {
            id: "dep-1".into(),
            name: "dep.bin".into(),
            sha256: dep_sha.clone(),
            size: dep_size,
            platform: current_platform().into(),
            runner_id: "r1".into(),
            local_path: dep_file.to_string_lossy().into_owned(),
            stored: false,
        }],
    };

    // Missing DEP_SHA makes receipt mismatch -> must fail cleanly and still archive build.log & manifest.json.
    let (_tx, rx) = watch::channel(false);
    let fail_res = execute_attempt(&cfg, dir.path(), &spec, "r1", rx.clone(), None, vec!["super-secret-value-12345".into()]).await.unwrap();
    assert_eq!(fail_res.status, "failed");
    assert!(Path::new(&fail_res.archive_dir).join("build.log").is_file());
    assert!(Path::new(&fail_res.archive_dir).join("manifest.json").is_file());
    let fail_log = std::fs::read_to_string(Path::new(&fail_res.archive_dir).join("build.log")).unwrap();
    assert!(!fail_log.contains("super-secret-value-12345"), "log was:\n{fail_log}");
    assert!(fail_log.contains("[REDACTED]"), "log was:\n{fail_log}");

    // Verify matching receipt succeeds (skip shell receipt injection on Windows where cmd quoting differs).
    #[cfg(not(windows))]
    {
        let mut ok_cfg = cfg.clone();
        let receipt_script = "mkdir -p out && cp hello.txt out/pkg.txt && echo token=super-secret-value-12345 && printf '[{{\"id\":\"dep-1\",\"sha256\":\"__SHA__\"}}]' > \"$UNIACTION_BUILD_DEPENDENCY_RECEIPT\"".replace("__SHA__", &dep_sha);
        ok_cfg.recipes.get_mut("sample").unwrap().steps = vec![vec!["sh".into(), "-c".into(), receipt_script]];
        let mut ok_spec = spec.clone();
        ok_spec.attempt = 2;
        let ok_res = execute_attempt(&ok_cfg, dir.path(), &ok_spec, "r1", rx, None, vec!["super-secret-value-12345".into()]).await.unwrap();
        assert_eq!(ok_res.status, "succeeded", "error: {}", ok_res.error);
        assert!(ok_res.artifacts.iter().any(|a| a.role == "package" && a.name == "pkg.txt"));
        assert!(ok_res.artifacts.iter().any(|a| a.role == "log" && a.name == "build.log"));
        assert!(ok_res.artifacts.iter().any(|a| a.role == "provenance" && a.name == "manifest.json"));
        let ok_log = std::fs::read_to_string(Path::new(&ok_res.archive_dir).join("build.log")).unwrap();
        assert!(!ok_log.contains("super-secret-value-12345"));
        let manifest: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(Path::new(&ok_res.archive_dir).join("manifest.json")).unwrap()).unwrap();
        assert_eq!(manifest["sourceSha"], json!(sha));
        assert_eq!(manifest["recipeSha256"].as_str().unwrap().len(), 64);
    }

    // Disallowed repository must be rejected immediately.
    let mut bad_spec = spec;
    bad_spec.attempt = 3;
    bad_spec.repository = "evil/repo".into();
    assert!(execute_attempt(&cfg, dir.path(), &bad_spec, "r1", watch::channel(false).1, None, vec![]).await.is_err());
}

#[cfg(not(windows))]
#[tokio::test]
async fn isolated_attempt_cancels_running_step_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let repo_dir = dir.path().join("repo");
    let (clone_url, sha) = init_local_git_repo(&repo_dir);
    let cfg = sample_config(
        &dir.path().join("work"),
        &dir.path().join("archive"),
        "acme/demo",
        RecipeSpec {
            accepts_dependencies: false,
            steps: vec![vec!["sleep".into(), "30".into()]],
            artifacts: vec!["hello.txt".into()],
        },
    );
    let spec = AttemptSpec {
        run_id: "run-cancel".into(),
        job_id: "job-cancel".into(),
        attempt: 1,
        repository: "acme/demo".into(),
        clone_url: Some(clone_url),
        source_sha: sha,
        version: "0.1.0".into(),
        build_number: "1".into(),
        platform: current_platform().into(),
        recipe_key: "sample".into(),
        tag: String::new(),
        dependencies: vec![],
    };
    let (tx, rx) = watch::channel(false);
    let handle = tokio::spawn(async move {
        execute_attempt(&cfg, &dir.path().to_path_buf(), &spec, "r1", rx, None, vec![]).await
    });
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    let _ = tx.send(true);
    let res = tokio::time::timeout(std::time::Duration::from_secs(5), handle).await.unwrap().unwrap().unwrap();
    assert_eq!(res.status, "canceled");
}
