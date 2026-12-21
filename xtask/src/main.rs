//! 仓库级检查。
//!
//! `cargo run -p xtask -- check-deps` 校验内部 crate 的依赖方向，
//! 让 ROADMAP 的架构约束从第一天就可执行，而不是靠 code review 记着。

use std::collections::BTreeMap;
use std::process::ExitCode;

use cargo_metadata::{DependencyKind, MetadataCommand};

/// 允许的依赖边。未登记的边一律视为架构违规。
const ALLOWED: &[(&str, &[&str])] = &[
    ("pcb-ir", &[]),
    ("pcb-geom", &["pcb-ir"]),
    ("pcb-io", &["pcb-ir", "pcb-geom"]),
    ("pcb-render", &["pcb-ir", "pcb-geom"]),
    ("pcb-core", &["pcb-ir", "pcb-geom"]),
    ("pcb-drc", &["pcb-ir", "pcb-geom", "pcb-core"]),
    ("pcb-route", &["pcb-ir", "pcb-geom", "pcb-core"]),
    (
        "pcb-session",
        &[
            "pcb-ir",
            "pcb-geom",
            "pcb-core",
            "pcb-render",
            "pcb-io",
            "pcb-route",
        ],
    ),
    (
        "pcb-cli",
        &[
            "pcb-ir",
            "pcb-geom",
            "pcb-io",
            "pcb-core",
            "pcb-drc",
            "pcb-route",
            "pcb-render",
            "pcb-session",
        ],
    ),
    ("pcb-wasm", &["pcb-ir", "pcb-core", "pcb-session"]),
    ("pcb-viewer", &["pcb-ir", "pcb-io", "pcb-render"]),
    ("pcb-app", &["pcb-session"]),
    ("xtask", &[]),
];

fn main() -> ExitCode {
    let meta = match MetadataCommand::new().no_deps().exec() {
        Ok(m) => m,
        Err(e) => {
            eprintln!("cargo metadata 失败: {e}");
            return ExitCode::FAILURE;
        }
    };

    let table: BTreeMap<&str, &[&str]> = ALLOWED.iter().copied().collect();
    let mut violations: Vec<String> = Vec::new();

    for pkg in &meta.packages {
        let name = pkg.name.to_string();
        let Some(allowed) = table.get(name.as_str()) else {
            violations.push(format!("{name}: 未在 xtask 的 ALLOWED 表中登记"));
            continue;
        };

        for dep in &pkg.dependencies {
            // 只检查内部（path）依赖的普通依赖；dev/build 允许向上放宽。
            if dep.path.is_none() || dep.kind != DependencyKind::Normal {
                continue;
            }
            let dep_name = dep.name.clone();
            if !allowed.contains(&dep_name.as_str()) {
                violations.push(format!("{name} → {dep_name}: 违反依赖方向"));
            }
        }
    }

    if violations.is_empty() {
        println!("check-deps: OK（{} 个 crate）", meta.packages.len());
        ExitCode::SUCCESS
    } else {
        eprintln!("check-deps: 发现 {} 处违规", violations.len());
        for v in &violations {
            eprintln!("  - {v}");
        }
        ExitCode::FAILURE
    }
}
