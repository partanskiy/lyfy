mod common;
use common::Fixture;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn installed(f: &Fixture) {
    let local = f.root.join("var/lib/pacman/local");
    let package = local.join("demo-1-1");
    fs::create_dir_all(&package).unwrap();
    fs::write(local.join("ALPM_DB_VERSION"), "9\n").unwrap();
    fs::write(
        package.join("desc"),
        "%NAME%\ndemo\n\n%VERSION%\n1-1\n\n%REASON%\n0\n\n",
    )
    .unwrap();
    fs::write(package.join("files"), "%FILES%\n\n").unwrap();
}

fn archive(f: &Fixture) -> PathBuf {
    let staging = f.temp.path().join("package-input");
    fs::create_dir_all(staging.join("usr/bin")).unwrap();
    fs::write(staging.join(".PKGINFO"), "pkgname = demo\npkgbase = demo\npkgver = 1-1\npkgdesc = Synthetic package\nbuilddate = 1\npackager = Test\nsize = 7\narch = x86_64\n").unwrap();
    fs::write(staging.join("usr/bin/demo"), "binary\n").unwrap();
    let archive = f.temp.path().join("demo.pkg.tar");
    assert!(
        Command::new("/usr/bin/bsdtar")
            .arg("-cf")
            .arg(&archive)
            .arg("-C")
            .arg(staging)
            .args([".PKGINFO", "usr"])
            .status()
            .unwrap()
            .success()
    );
    archive
}

fn git(path: &Path, args: &[&str]) -> String {
    let output = Command::new("/usr/bin/git")
        .arg("-C")
        .arg(path)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}

#[test]
fn retained_package_archives_round_trip_after_the_original_disappears() {
    for format in ["directory", "git"] {
        let f = Fixture::new();
        installed(&f);
        fs::write(
            f.temp.path().join(".gitconfig"),
            "[user]\nname=Test\nemail=test@example.invalid\n",
        )
        .unwrap();
        let package = archive(&f);
        let digest = hash(&fs::read(&package).unwrap());
        let sources = json!([{"package":"demo","kind":"archive","path":package,
            "sha256":digest,"retain":true}])
        .to_string();
        let export = f.temp.path().join("state.lyfy");
        f.ok(&[
            "save",
            "--check_packages",
            "true",
            "--storage_format",
            format,
            "--package_sources",
            &sources,
            "--export_file",
            export.to_str().unwrap(),
        ]);
        if format == "directory" {
            assert_eq!(f.snapshot("laptop")["schema"], 9);
            assert!(f.data.join("objects").join(&digest).exists());
        } else {
            assert!(f.data.join("hosts/laptop/assets").join(&digest).exists());
        }
        fs::remove_file(package).unwrap();
        let imported = f.temp.path().join("imported");
        f.ok(&[
            "save",
            "--check_packages",
            "true",
            "--data_dir",
            imported.to_str().unwrap(),
            "--import_file",
            export.to_str().unwrap(),
        ]);
        assert!(imported.join("objects").join(&digest).exists());
        f.ok(&[
            "apply",
            "--check_packages",
            "true",
            "--data_dir",
            imported.to_str().unwrap(),
        ]);
    }
}

#[test]
fn pinned_aur_recipe_and_auxiliary_inputs_are_copied_without_evaluation() {
    let f = Fixture::new();
    installed(&f);
    let recipe = f.temp.path().join("recipe");
    fs::create_dir(&recipe).unwrap();
    let sentinel = f.temp.path().join("must-not-exist");
    let original = format!(
        "touch '{}'\npkgname=demo\npkgver=1\npkgrel=1\n",
        sentinel.display()
    );
    fs::write(recipe.join("PKGBUILD"), &original).unwrap();
    fs::write(recipe.join("patch"), "auxiliary patch\n").unwrap();
    git(&recipe, &["init", "--initial-branch=main"]);
    git(&recipe, &["config", "user.name", "Test"]);
    git(&recipe, &["config", "user.email", "test@example.invalid"]);
    git(
        &recipe,
        &[
            "remote",
            "add",
            "origin",
            "https://aur.archlinux.org/demo.git",
        ],
    );
    git(&recipe, &["add", "."]);
    git(&recipe, &["commit", "-m", "test: recipe"]);
    let revision = git(&recipe, &["rev-parse", "HEAD"]);
    fs::write(recipe.join("PKGBUILD"), "modified after pin\n").unwrap();
    let source = f.temp.path().join("input.tar");
    fs::write(&source, "source input\n").unwrap();
    let sources = json!([{"package":"demo","kind":"aur_recipe","path":recipe,
        "pkgbase":"demo","revision":revision,"build_requirements":["bash>=5"],
        "sources":[{"name":"input.tar","path":source,"sha256":hash(b"source input\n"),"size":13}]}])
    .to_string();
    f.ok(&[
        "save",
        "--check_packages",
        "true",
        "--package_sources",
        &sources,
    ]);
    let state = f.snapshot("laptop");
    assert_eq!(state["schema"], 9);
    assert_eq!(state["packages"][0]["origin"]["kind"], "recipe");
    assert_eq!(
        state["packages"][0]["origin"]["source"]["files"]["PKGBUILD"]["content"]["sha256"],
        hash(original.as_bytes())
    );
    assert!(
        f.data
            .join("objects")
            .join(hash(b"auxiliary patch\n"))
            .exists()
    );
    assert!(
        f.data
            .join("objects")
            .join(hash(b"source input\n"))
            .exists()
    );
    assert!(!sentinel.exists());
    assert_eq!(git(&recipe, &["rev-parse", "HEAD"]), revision);
    assert!(f.read("etc/example.conf").contains("common"));
}

