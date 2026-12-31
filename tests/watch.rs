use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

use chrono::Utc;
use serde_json::{Value, json};
use stakeout::diff::{self, Version};
use stakeout::repo::Repo;
use stakeout::sessions::{self, Action};

fn git(dir: &Path, args: &[&str]) {
    let identity = ["-c", "user.name=test", "-c", "user.email=test@example.com"];
    let status = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(identity)
        .args(args)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

fn log(path: &Path, cwd: &Path, tool: &str, input: Value) {
    let entry = |block: Value| json!({ "timestamp": Utc::now().to_rfc3339(), "cwd": cwd, "message": { "content": [block] } });
    let call = entry(json!({ "type": "tool_use", "id": "1", "name": tool, "input": input }));
    let result = entry(json!({ "type": "tool_result", "tool_use_id": "1" }));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("{call}\n{result}\n")).unwrap();
}

#[test]
fn reports_edits_from_two_worktrees_with_their_diffs() {
    let temp = dunce::canonicalize(std::env::temp_dir()).unwrap();
    let base = temp.join(format!("stakeout-watch-{}", std::process::id()));
    let (app, login, logs) = (base.join("app"), base.join("login"), base.join("logs"));
    fs::create_dir_all(app.join("src")).unwrap();
    fs::write(app.join("src").join("a.rs"), "let a = 1;\n").unwrap();
    git(&app, &["init", "-q", "-b", "main"]);
    git(&app, &["add", "."]);
    git(&app, &["commit", "-qm", "start"]);
    git(
        &app,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "login",
            login.to_str().unwrap(),
        ],
    );

    for (name, tree) in [("one", &app), ("two", &login)] {
        let file = tree.join("src").join("a.rs");
        fs::write(&file, format!("let a = 1;\nlet name = \"{name}\";\n")).unwrap();
        log(
            &logs.join("project").join(format!("{name}.jsonl")),
            tree,
            "Edit",
            json!({ "file_path": file }),
        );
    }

    let (tx, events) = mpsc::channel();
    let repo = Repo::open(&app).unwrap();
    sessions::watch(repo, vec![logs], Duration::from_secs(60), tx);
    let mut seen: Vec<_> = (0..2)
        .map(|_| events.recv_timeout(Duration::from_secs(20)).unwrap())
        .collect();
    seen.sort_by(|a, b| a.agent.cmp(&b.agent));

    let summary: Vec<_> = seen
        .iter()
        .map(|e| {
            (
                e.agent.as_str(),
                e.worktree.name.as_str(),
                e.path.as_str(),
                e.action,
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("one", "main", "src/a.rs", Action::Write),
            ("two", "login", "src/a.rs", Action::Write)
        ]
    );

    let (request, requests) = mpsc::channel();
    let (results, diffs) = mpsc::channel();
    diff::spawn_loader(requests, results);
    for event in seen {
        request
            .send(Version {
                worktree: event.worktree,
                path: event.path,
            })
            .unwrap();
        let (_, diff) = diffs.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!((diff.added, diff.removed), (1, 0));
    }
    let _ = fs::remove_dir_all(base);
}
