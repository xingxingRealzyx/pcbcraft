//! Generate the typed command surface from the same catalog used for discovery.
use crate::{Cli, Cmd, operations};
use clap::{Arg, Args, Command, CommandFactory, FromArgMatches};
use pcb_session::design::{catalog, desktop::live_read};
use serde_json::{Value, json};
use std::{env, fs, path::PathBuf};

#[derive(Debug, Args)]
pub struct Design {
    /// 方法名，如 document.summary。省略时查询 workspace.get
    pub method: Option<String>,
    /// JSON 参数对象，或 @参数文件.json
    #[arg(long, default_value = "{}")]
    pub params: String,
    /// 独立会话，按顺序打开文档，最后一个为活动文档
    #[arg(long, value_name = "FILE")]
    pub open: Vec<PathBuf>,
    /// 通过本机 agent.json 查询桌面或提交编辑提案
    #[arg(long, value_name = "AGENT_JSON", conflicts_with = "open")]
    pub attach: Option<PathBuf>,
    /// 逐行读取 method / params。可用 as 命名返回值，bind 从先前结果填入参数
    #[arg(long, conflicts_with_all = ["method", "params", "result", "save_as"])]
    pub batch: bool,
    /// 批处理中遇到第一条错误或 expect 条件不满足立即退出
    #[arg(long, requires = "batch")]
    pub fail_fast: bool,
    /// 将本次调用的 JSON 结果保存到新文件
    #[arg(long, value_name = "JSON")]
    pub result: Option<PathBuf>,
    /// 操作完成后将活动文档另存为新文件（不覆盖源文件）
    #[arg(long, conflicts_with = "attach", value_name = "FILE")]
    pub save_as: Option<PathBuf>,
    /// 输出机器可读的方法目录
    #[arg(long, conflicts_with_all = ["method","batch","open","params","save_as","result"])]
    pub list: bool,
}
#[derive(Debug, Args)]
pub struct List {
    /// 方法名或命令组，例如 `board`、`board.width_review`
    pub method: Option<String>,
    /// 输出包含参数、访问方式和作用的 JSON
    #[arg(long)]
    pub json: bool,
}

pub fn batch_only(method: &str) -> bool {
    (method.starts_with("history.") && method != "history.video")
        || (method.starts_with("task.")
            && !matches!(method, "task.next" | "task.trial" | "task.auto"))
}

pub fn methods() -> Vec<Value> {
    let Value::Array(mut items) = catalog::methods() else {
        unreachable!()
    };
    items.extend(operations::methods());
    for item in &mut items {
        let m = item["method"].as_str().unwrap();
        let desktop = live_read(m)
            || matches!(
                m,
                "edit.propose" | "task.trial" | "task.auto" | "query.probe"
            )
            || operations::snapshot_method(m);
        if m == "project.create" {
            item["params"].as_array_mut().unwrap().push(json!("path"));
            item["description"] = json!(
                "新建 sheet、two_layer、multi_layer 或 multi_sheet 工程（2 至 64 偶数层），可用 --path 保存到新目录"
            );
        }
        let m = item["method"].as_str().unwrap();
        let batch = batch_only(m);
        item["headless"] = json!(!matches!(
            m,
            "edit.propose" | "view.capture" | "view.describe"
        ));
        item["batch_only"] = json!(batch);
        item["attached"] = json!(desktop);
    }
    items.sort_unstable_by(|a, b| a["method"].as_str().cmp(&b["method"].as_str()));
    items
}

pub fn list(query: &List) -> Result<(), String> {
    let mut selected = methods();
    if let Some(filter) = &query.method {
        let name = filter.replace('-', "_");
        selected.retain(|v| {
            v["method"] == name
                || v["method"].as_str().unwrap().split('.').next() == Some(name.as_str())
        });
        if selected.is_empty() {
            return Err(format!("未登记的命令 {filter}"));
        }
    }
    if query.json {
        if query.method.is_some() && selected.len() == 1 {
            println!("{}", selected[0]);
        } else {
            println!("{}", Value::Array(selected));
        }
    } else {
        for entry in selected {
            let name = entry["method"].as_str().unwrap();
            let scope = match (entry["headless"].as_bool(), entry["attached"].as_bool()) {
                (Some(false), _) => "desktop",
                (_, Some(true)) => "both",
                _ => "local",
            };
            println!(
                "{name:<28} {scope:<8} {}",
                entry["description"].as_str().unwrap()
            );
            if query.method.as_ref().is_some_and(|s| s.contains('.')) {
                println!(
                    "  参数 {}  必填 {}  操作 {}  预览 {}",
                    entry["params"], entry["required"], entry["effect"], entry["preview"]
                );
            }
        }
    }
    Ok(())
}

pub fn input(text: &str) -> Result<Value, String> {
    if let Some(path) = text.strip_prefix('@') {
        let bytes = fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        serde_json::from_slice(&bytes).map_err(|e| format!("{path}: {e}"))
    } else {
        serde_json::from_str(text).map_err(|e| format!("无效 JSON 参数 {e}"))
    }
}

fn fields(entry: &Value) -> impl Iterator<Item = &str> {
    entry["params"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
}
fn flag(field: &str) -> String {
    if field == "params" {
        "arguments".into()
    } else {
        field.replace('_', "-")
    }
}
fn group_name(group: &str) -> &str {
    match group {
        "board" => "布线、叠层、规则检查、物理仿真与制造输出",
        "component" => "器件模型绑定、验证和采样",
        "database" => "连接和查询 SQLite 器件库",
        "document" => "文档编辑、剪贴板、撤销、重做和保存",
        "edit" => "预览变更或向桌面提交提案",
        "example" => "打开示例设计",
        "history" => "记录修订与导出回放",
        "library" => "资源管理、编译和提取",
        "object" => "图元查询、增删改和批量操作",
        "application" => "参数化应用电路、布局与复验",
        "parts" => "选件、导入、放置和替换",
        "project" => "创建工程、关联板图与多页保存",
        "preferences" => "读取或修改工作台的语言、主题、快捷键和恢复设置",
        "query" => "按条件、位置或引脚关联查找对象",
        "sheet" => "原理图、电气检查、电路仿真、网表与板图同步",
        "simulation" => "比较仿真工况与覆盖情况",
        "snapshot" => "保存恢复点或创建独立副本",
        "system" => "版本和运行环境",
        "view" => "查询已连接的桌面画布",
        "workspace" => "列出会话与当前文档",
        _ => group,
    }
}
fn action(entry: &Value) -> Command {
    let (_, method) = entry["method"].as_str().unwrap().split_once('.').unwrap();
    let mut cmd = Command::new(method.replace('_',"-"))
        .about(entry["description"].as_str().unwrap().to_string())
        .after_help("参数名用短横线，嵌套值可写 JSON 或 @文件。输入原生方法参数可用 --params。独立会话的编辑留在内存，需保存时使用 --save-as 或批处理 document.save。")
        .arg(Arg::new("open").long("open").value_name("FILE").action(clap::ArgAction::Append).help("打开文档，可重复，最后一个为活动文档"))
        .arg(Arg::new("attach").long("attach").value_name("AGENT_JSON").conflicts_with_all(["open","save-as"]).help("连接桌面已打开的文档，保留审批边界"))
        .arg(Arg::new("params").long("params").value_name("JSON").help("参数对象或 @文件.json"))
        .arg(Arg::new("result").long("result").value_name("JSON").help("将返回值写入新文件"))
        .arg(Arg::new("save-as").long("save-as").value_name("FILE").help("将活动文档另存为新文件"))
        .arg(Arg::new("json").long("json").action(clap::ArgAction::SetTrue).help("输出 JSON（默认）"));
    if entry["method"]
        .as_str()
        .is_some_and(|m| m.starts_with("task."))
    {
        cmd = cmd.after_help("task.auto 可单次运行并返回检查点。继续编辑使用同一 pcb design --batch 进程。附着桌面可查询任务、提交试算、在已有任务中继续探索。");
    } else if entry["batch_only"] == true {
        cmd = cmd.after_help("此命令仅在 pcb design --batch 进程中保留状态。请在同一批处理中执行 history.start、编辑和导出。");
    }
    if method.contains('_') {
        cmd = cmd.alias(method.to_string());
    }
    for field in fields(entry) {
        let key = flag(field);
        let mut arg = Arg::new(key.clone())
            .long(key)
            .allow_negative_numbers(true)
            .value_name(
                if entry["required"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|s| s == field)
                {
                    "REQUIRED"
                } else {
                    "VALUE"
                },
            );
        if field == "path" {
            arg = arg.visible_alias("out");
        }
        if matches!(
            field,
            "preview"
                | "mirrored"
                | "labels"
                | "estimates"
                | "components"
                | "mask"
                | "silk"
                | "overwrite"
                | "discard"
                | "strict"
                | "block_warnings"
                | "include_hidden"
                | "allow_partial"
                | "shove_vias"
                | "widen_only"
                | "tighten_continuity"
                | "width_locked"
                | "include_documents"
                | "include_geometry"
                | "remove"
                | "remove_islands"
                | "power_first"
                | "staged"
                | "electrothermal"
                | "reroute"
                | "all"
                | "transient"
        ) {
            arg = arg.num_args(0..=1).default_missing_value("true");
        }
        cmd = cmd.arg(arg);
    }
    cmd
}
fn value(field: &str, text: &str) -> Result<Value, String> {
    // Keep numeric-looking pin numbers, names, IDs and filenames as text.
    if matches!(
        field,
        "net"
            | "group"
            | "zone_id"
            | "targets"
            | "reference_layer"
            | "name"
            | "path"
            | "destination"
            | "objective"
            | "layer"
            | "kind"
            | "type"
            | "value"
            | "id"
            | "reference"
            | "document_id"
            | "part_id"
            | "prefix"
            | "text"
            | "mode"
            | "end_layer"
            | "via_type"
            | "parent"
            | "board_id"
            | "algorithm"
            | "source"
            | "from_pad"
            | "to_pad"
            | "negative_from_pad"
            | "negative_to_pad"
            | "signal_net"
            | "negative_net"
            | "ground_net"
            | "ground_source"
            | "asset_name"
            | "asset_id"
            | "component_id"
            | "instance_id"
            | "template"
            | "new_name"
            | "highlight_net"
            | "action"
            | "facet"
            | "format"
            | "method"
            | "example"
            | "field"
            | "view"
            | "theme"
            | "backend"
            | "engine"
            | "unit"
            | "manifest_path"
            | "symbol_path"
            | "footprint_path"
            | "land_reference_path"
            | "archive"
            | "axis"
            | "order"
            | "key"
            | "style"
            | "handle"
            | "width_source"
            | "inherit_id"
            | "query"
            | "category"
            | "library_id"
            | "clipboard_id"
            | "symbol_name"
            | "footprint_part_id"
            | "expected_fingerprint"
            | "expected_plan_sha256"
            | "expected_evidence_sha256"
            | "antenna_dir"
            | "expected_antenna_sha256"
            | "evidence_dir"
            | "preview_sha256"
            | "previous_manifest"
            | "expected_model_key"
            | "expected_current"
            | "expected_sha256"
            | "table"
            | "mpn"
            | "symbol"
            | "footprint"
            | "pin"
            | "pad_id"
            | "anchor_id"
            | "sheet_id"
            | "drive"
            | "ground"
    ) {
        return Ok(json!(text));
    }
    if text.starts_with(['@', '{', '[', '"']) {
        return input(text);
    }
    Ok(serde_json::from_str(text).unwrap_or_else(|_| json!(text)))
}
fn design_from_options(entry: &Value, args: &clap::ArgMatches) -> Result<Cli, String> {
    let get = |key: &str| args.get_one::<String>(key);
    let mut p = input(get("params").map_or("{}", String::as_str))?;
    let obj = p.as_object_mut().ok_or("--params 需要 JSON 对象")?;
    for field in fields(entry) {
        if let Some(raw) = get(&flag(field)) {
            if obj.contains_key(field) {
                return Err(format!("重复参数 {field}"));
            }
            let arg = if field == "template"
                && entry["method"]
                    .as_str()
                    .is_some_and(|m| m.starts_with("application."))
            {
                input(raw)?
            } else {
                value(field, raw)?
            };
            obj.insert(field.to_string(), arg);
        }
    }
    Ok(Cli {
        cmd: Cmd::Design(Design {
            method: entry["method"].as_str().map(str::to_owned),
            params: p.to_string(),
            open: args
                .get_many::<String>("open")
                .into_iter()
                .flatten()
                .map(PathBuf::from)
                .collect(),
            attach: get("attach").map(PathBuf::from),
            result: get("result").map(PathBuf::from),
            save_as: get("save-as").map(PathBuf::from),
            batch: false,
            fail_fast: false,
            list: false,
        }),
    })
}

pub fn parse() -> Result<Cli, String> {
    let tokens = env::args_os().collect::<Vec<_>>();
    let word = |i: usize| tokens.get(i).and_then(|s| s.to_str()).unwrap_or("");
    let root = if word(1) == "help" { word(2) } else { word(1) };
    if matches!(
        root,
        "design" | "commands" | "summary" | "conform" | "write" | "dump" | "drc" | "roundtrip"
    ) && word(1) != "help"
    {
        return Ok(<Cli as clap::Parser>::parse());
    }
    let entries = methods();
    let mut groups = std::collections::BTreeMap::new();
    let mut app = Cli::command();
    for entry in &entries {
        let (group, sub) = entry["method"].as_str().unwrap().split_once('.').unwrap();
        if sub.contains('/') {
            continue;
        }
        if group == "render" {
            app = app.mut_subcommand("render", |cmd| {
                cmd.subcommand_negates_reqs(true)
                    .args_conflicts_with_subcommands(true)
                    .subcommand(action(entry))
            });
        } else {
            let cmd = groups.remove(group).unwrap_or_else(|| {
                Command::new(group.to_owned())
                    .about(group_name(group).to_owned())
                    .subcommand_required(true)
                    .arg_required_else_help(true)
            });
            groups.insert(group, cmd.subcommand(action(entry)));
        }
    }
    let app = app.subcommands(groups.into_values());
    let args = app.get_matches_from(tokens);
    if let Some((group, sub)) = args.subcommand() {
        if let Some((name, options)) = sub.subcommand() {
            let method = format!("{group}.{}", name.replace('-', "_"));
            let entry = entries
                .iter()
                .find(|e| e["method"] == method)
                .ok_or("未知的设计方法")?;
            return design_from_options(entry, options);
        }
    }
    Cli::from_arg_matches(&args).map_err(|e| e.to_string())
}
