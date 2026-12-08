//! Automatic project stack detection (`Angular`, `Next.js`, `React`, `Vue`, `Nuxt`, `Svelte`,
//! `Flutter`, `Rust`, `TypeScript/Node`) so Kounter adapts type-checking, feature discovery,
//! and preflight diagnostics to any repository instead of assuming Angular-only structure.

use std::path::Path;

use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StackProfile {
    pub id: &'static str,
    pub label: &'static str,
    pub typecheck_label: &'static str,
    pub feature_roots: &'static [&'static str],
}

const ANGULAR_ROOTS: &[&str] = &["src/app/features", "src/app/pages", "src/app/modules", "src/features"];
const NEXTJS_ROOTS: &[&str] = &["src/features", "src/app", "app", "src/pages", "pages", "src/modules"];
const REACT_ROOTS: &[&str] = &["src/features", "src/pages", "src/modules", "src/views", "src/components"];
const VUE_ROOTS: &[&str] = &["src/features", "src/views", "src/pages", "src/modules", "pages"];
const SVELTE_ROOTS: &[&str] = &["src/lib/views", "src/routes", "src/features", "src/lib/features"];
const FLUTTER_ROOTS: &[&str] = &["lib/features", "lib/modules", "lib/pages", "lib/screens", "lib/views"];
const RUST_ROOTS: &[&str] = &["src", "crates"];
const GENERIC_ROOTS: &[&str] = &[
    "src/app/features",
    "src/features",
    "src/modules",
    "src/app/pages",
    "src/pages",
    "src/views",
    "src/lib/views",
    "lib/features",
];

fn has_pkg_dep(pkg_json: &serde_json::Value, name: &str) -> bool {
    for section in ["dependencies", "devDependencies", "peerDependencies"] {
        if pkg_json
            .get(section)
            .and_then(|v| v.as_object())
            .map(|obj| obj.contains_key(name))
            .unwrap_or(false)
        {
            return true;
        }
    }
    false
}

fn has_any_file(repo_root: &Path, candidates: &[&str]) -> bool {
    candidates.iter().any(|rel| repo_root.join(rel).is_file())
}

/// Detects the primary stack of `repo_root` by inspecting standard manifest files.
pub fn detect_stack_profile(repo_root: &Path) -> StackProfile {
    if repo_root.as_os_str().is_empty() || !repo_root.is_dir() {
        return StackProfile {
            id: "unknown",
            label: "Chưa xác định",
            typecheck_label: "Type-Check / Compiler",
            feature_roots: GENERIC_ROOTS,
        };
    }

    let pkg_json = std::fs::read_to_string(repo_root.join("package.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok());

    // 1. Angular
    if repo_root.join("angular.json").is_file()
        || pkg_json.as_ref().map(|p| has_pkg_dep(p, "@angular/core")).unwrap_or(false)
    {
        return StackProfile {
            id: "angular",
            label: "Angular",
            typecheck_label: "Angular / TypeScript Compiler (ngc / tsc)",
            feature_roots: ANGULAR_ROOTS,
        };
    }

    // 2. Flutter / Dart
    if repo_root.join("pubspec.yaml").is_file() {
        return StackProfile {
            id: "flutter",
            label: "Flutter / Dart",
            typecheck_label: "Dart / Flutter Analyzer (dart analyze)",
            feature_roots: FLUTTER_ROOTS,
        };
    }

    // 3. Next.js
    if has_any_file(
        repo_root,
        &["next.config.js", "next.config.mjs", "next.config.ts", "next.config.cjs"],
    ) || pkg_json.as_ref().map(|p| has_pkg_dep(p, "next")).unwrap_or(false)
    {
        return StackProfile {
            id: "nextjs",
            label: "Next.js",
            typecheck_label: "TypeScript Compiler (tsc)",
            feature_roots: NEXTJS_ROOTS,
        };
    }

    // 4. Nuxt / Vue
    if has_any_file(repo_root, &["nuxt.config.ts", "nuxt.config.js", "nuxt.config.mjs"])
        || pkg_json.as_ref().map(|p| has_pkg_dep(p, "nuxt")).unwrap_or(false)
    {
        return StackProfile {
            id: "nuxt",
            label: "Nuxt / Vue",
            typecheck_label: "TypeScript / Vue Compiler (vue-tsc / tsc)",
            feature_roots: VUE_ROOTS,
        };
    }
    if pkg_json.as_ref().map(|p| has_pkg_dep(p, "vue")).unwrap_or(false) {
        return StackProfile {
            id: "vue",
            label: "Vue",
            typecheck_label: "TypeScript / Vue Compiler (vue-tsc / tsc)",
            feature_roots: VUE_ROOTS,
        };
    }

    // 5. Svelte / SvelteKit
    if has_any_file(repo_root, &["svelte.config.js", "svelte.config.mjs", "svelte.config.ts"])
        || pkg_json.as_ref().map(|p| has_pkg_dep(p, "svelte")).unwrap_or(false)
    {
        return StackProfile {
            id: "svelte",
            label: "Svelte",
            typecheck_label: "Svelte / TypeScript Check (svelte-check / tsc)",
            feature_roots: SVELTE_ROOTS,
        };
    }

    // 6. React
    if pkg_json.as_ref().map(|p| has_pkg_dep(p, "react")).unwrap_or(false) {
        return StackProfile {
            id: "react",
            label: "React",
            typecheck_label: "TypeScript Compiler (tsc)",
            feature_roots: REACT_ROOTS,
        };
    }

    // 7. Rust (standalone or Tauri backend)
    if repo_root.join("Cargo.toml").is_file() {
        return StackProfile {
            id: "rust",
            label: "Rust",
            typecheck_label: "Rust Compiler (cargo check)",
            feature_roots: RUST_ROOTS,
        };
    }

    // 8. Generic TypeScript / Node
    if repo_root.join("tsconfig.json").is_file()
        || pkg_json.as_ref().map(|p| has_pkg_dep(p, "typescript")).unwrap_or(false)
    {
        return StackProfile {
            id: "typescript",
            label: "TypeScript / Node",
            typecheck_label: "TypeScript Compiler (tsc)",
            feature_roots: GENERIC_ROOTS,
        };
    }
    if pkg_json.is_some() {
        return StackProfile {
            id: "node",
            label: "Node.js",
            typecheck_label: "Node.js / JS Check",
            feature_roots: GENERIC_ROOTS,
        };
    }

    StackProfile {
        id: "unknown",
        label: "Dự án tổng quát",
        typecheck_label: "Type-Check / Compiler",
        feature_roots: GENERIC_ROOTS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_angular_nextjs_flutter_svelte_and_rust_stacks() {
        let tmp = tempfile::tempdir().unwrap();

        let ng = tmp.path().join("ng");
        std::fs::create_dir_all(&ng).unwrap();
        std::fs::write(ng.join("angular.json"), "{}").unwrap();
        assert_eq!(detect_stack_profile(&ng).id, "angular");

        let next = tmp.path().join("next");
        std::fs::create_dir_all(&next).unwrap();
        std::fs::write(next.join("package.json"), r#"{"dependencies":{"next":"15.0.0","react":"19.0.0"}}"#).unwrap();
        assert_eq!(detect_stack_profile(&next).id, "nextjs");

        let fl = tmp.path().join("flutter");
        std::fs::create_dir_all(&fl).unwrap();
        std::fs::write(fl.join("pubspec.yaml"), "name: demo\n").unwrap();
        assert_eq!(detect_stack_profile(&fl).id, "flutter");

        let sv = tmp.path().join("svelte");
        std::fs::create_dir_all(&sv).unwrap();
        std::fs::write(sv.join("package.json"), r#"{"devDependencies":{"svelte":"5.0.0"}}"#).unwrap();
        assert_eq!(detect_stack_profile(&sv).id, "svelte");

        let rs = tmp.path().join("rust");
        std::fs::create_dir_all(&rs).unwrap();
        std::fs::write(rs.join("Cargo.toml"), "[package]\nname=\"demo\"\n").unwrap();
        assert_eq!(detect_stack_profile(&rs).id, "rust");
    }
}
