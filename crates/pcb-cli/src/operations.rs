//! Operations derived from a native document snapshot or an explicit local artifact.
use crate::{commands, comparison, scene};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub fn snapshot_method(method: &str) -> bool {
    matches!(
        method,
        "render.2d"
            | "render.3d"
            | "render.assembly"
            | "render.glb"
            | "render.field"
            | "render.video"
            | "query.pick"
            | "query.region"
            | "snapshot.create"
    )
}

fn describe_render(mut define: impl FnMut(&str, &str, &str, &str)) {
    let select = "layers? types? net? object_ids? include_hidden?";
    let look = "finish? components? estimates? mask? silk?";
    let image = "view? width? height? opacity? field? layer?";
    define(
        "query.pick",
        "read",
        &format!("{select} x y tolerance_nm? offset? limit?"),
        "按纳米坐标拾取对象，返回候选列表",
    );
    define(
        "query.region",
        "read",
        &format!("{select} bounds_nm? mode? offset? limit?"),
        "按矩形范围查询对象，匹配相交或完全包含",
    );
    define(
        "render.2d",
        "export",
        &format!(
            "path {select} bounds_nm? padding_px? width? height? theme? mirrored? highlight_net? highlight_ids? labels? overwrite?"
        ),
        "离屏输出 PNG 或 SVG，可选图层、范围和高亮网络",
    );
    define(
        "render.assembly",
        "export",
        "path",
        "生成装配检查及模型来源报告",
    );
    define(
        "render.glb",
        "export",
        &format!("path {look}"),
        "输出板级 GLB 装配模型",
    );
    define(
        "render.3d",
        "export",
        &format!("path {look} {image} report?"),
        "输出三维 PNG，可叠加仿真结果",
    );
    define(
        "render.video",
        "export",
        &format!("path {look} {image} report? fps? seconds? transient?"),
        "导出旋转动画，使用 FFmpeg 编码",
    );
    define(
        "render.field",
        "export",
        &format!("path {look} {image} report"),
        "在板上绘制热场、地压降或磁场，report 接受 @报告文件",
    );
}

fn describe_layout(mut define: impl FnMut(&str, &str, &str, &str)) {
    for (method, params, description) in [
        ("object.move", "ids dx dy", "按纳米位移平移选中的图元"),
        (
            "object.rotate",
            "ids degrees?",
            "旋转选中的图元，默认 90 度",
        ),
        (
            "object.align",
            "ids axis anchor_id?",
            "沿 x 或 y 轴对齐多个对象",
        ),
        ("object.distribute", "ids axis", "沿 x 或 y 轴均匀分布对象"),
        (
            "object.pad_array",
            "rows columns first? x? y? pitch_x? pitch_y? w? h? layer? rotation? order?",
            "生成按行、按列或蛇形编号的焊盘阵列",
        ),
    ] {
        define(
            method,
            "edit",
            &format!("{params} document_id? expected_revision? preview?"),
            description,
        );
    }
}

fn describe_history(mut define: impl FnMut(&str, &str, &str, &str)) {
    let selectors = "document_id? expected_revision?";
    define(
        "history.start",
        "session",
        &format!("{selectors} width? height? theme? mirrored? layers? labels?"),
        "开始记录二维画面，随后文档修订自动捕获",
    );
    for (name, help) in [
        ("pause", "暂停录制"),
        ("resume", "继续录制"),
        ("clear", "清除会话记录"),
        ("list", "查看各帧修订和操作"),
    ] {
        define(&format!("history.{name}"), "session", selectors, help);
    }
    define(
        "history.export",
        "export",
        &format!("{selectors} path"),
        "写出桌面可读取的过程记录 JSON",
    );
    define(
        "history.video",
        "export",
        &format!("{selectors} path archive? seconds? fps?"),
        "从会话或桌面记录文件导出 MP4 / WebM",
    );
}

fn describe_project(mut define: impl FnMut(&str, &str, &str, &str)) {
    define(
        "project.plan",
        "read",
        "objective layer_count required_nets policy routing_rules? exempt_layers? required_pins? manufacturing? antenna_acceptance? antenna_designs? rf_cases?",
        "从需求推导验证任务，校验覆铜、内置仿真及射频工况，冻结计划指纹",
    );
    define(
        "project.antenna",
        "export",
        "antenna_designs antenna_dir antenna_acceptance? expected_antenna_sha256? mesh_only? origin_nm?",
        "布局前生成并比较 EMCraft 天线方案，给出满足限值的设计与净空条件",
    );
    define(
        "project.simulate",
        "export",
        "path objective layer_count required_nets policy routing_rules? exempt_layers? required_pins? manufacturing? antenna_acceptance? antenna_designs? rf_cases? expected_plan_sha256 evidence_dir",
        "从已保存工程生成天线模型，在本机运行 EMCraft，将原始报告写入新目录",
    );
    define(
        "project.compare",
        "read",
        "objective layer_count required_nets policy routing_rules? exempt_layers? required_pins? manufacturing? antenna_acceptance? antenna_designs? rf_cases? antenna_dir? expected_antenna_sha256? expected_plan_sha256 candidates",
        "按同一冻结计划独立重验多个已保存方案，保留达标基线或比较合格候选的外观",
    );
    define(
        "project.verify",
        "read",
        "path objective layer_count required_nets policy routing_rules? exempt_layers? required_pins? manufacturing? antenna_acceptance? antenna_designs? rf_cases? antenna_dir? expected_antenna_sha256? evidence_dir? expected_evidence_sha256? previous_manifest? requirement_evidence? expected_plan_sha256?",
        "离线复核已保存的单板工程，缺少硬性证据返回 HOLD",
    );
    define(
        "project.iterate",
        "export",
        "path work_dir attempts? objective layer_count required_nets policy routing_rules? exempt_layers? required_pins? manufacturing? antenna_acceptance? antenna_designs? rf_cases? antenna_dir? expected_antenna_sha256? evidence_dir? expected_evidence_sha256? previous_manifest? requirement_evidence? expected_plan_sha256",
        "在独立目录迭代修复并逐轮重验，回退退化方案，未通过不得交付",
    );
    define(
        "project.publish",
        "export",
        "path objective layer_count required_nets policy routing_rules? exempt_layers? required_pins? manufacturing? antenna_acceptance? antenna_designs? rf_cases? antenna_dir? expected_antenna_sha256? evidence_dir? expected_evidence_sha256? previous_manifest? requirement_evidence? expected_plan_sha256 expected_fingerprint destination",
        "重验通过并匹配评审指纹后，将制造包写入新目录",
    );
    define(
        "project.save",
        "export",
        "path document_id? expected_revision? all?",
        "将工程或工作区中的全部原生图纸保存到新目录",
    );
    define(
        "project.open",
        "session",
        "path",
        "打开工程目录，校验文档并恢复活动页",
    );
}

pub fn methods() -> Vec<Value> {
    let mut list = Vec::new();
    let mut define = |name: &str, effect: &str, fields: &str, description: &str| {
        let mut params = Vec::new();
        let mut required = Vec::new();
        for k in fields.split_ascii_whitespace() {
            if !k.ends_with('?') {
                required.push(k);
            }
            params.push(k.trim_end_matches('?'));
        }
        if snapshot_method(name) {
            params.extend(["document_id", "expected_revision"]);
        }
        let preview = if params.contains(&"preview") {
            "optional"
        } else {
            "none"
        };
        list.push(json!({"method":name,"params":params,"required":required,"description":description,"effect":effect,"preview":preview}));
    };
    describe_project(&mut define);
    define(
        "query.probe",
        "read",
        "sheet_id? board_id? reference? pin? pad_id? instance_id? net?",
        "双向查询关联原理图与 PCB 的器件、引脚和物理焊盘",
    );
    define(
        "query.measure",
        "read",
        "start end",
        "测量两点距离与带方向的轴向分量，输入坐标单位为纳米",
    );
    define(
        "system.info",
        "read",
        "",
        "本机命令行版本及可选渲染程序位置",
    );
    define(
        "example.open",
        "session",
        "example",
        "打开 stickhub 或在临时目录生成 ne555 示例",
    );
    describe_render(&mut define);
    describe_layout(&mut define);
    define(
        "simulation.compare",
        "read",
        "before after",
        "对比两次仿真工况、覆盖和指标，输入 @报告文件",
    );
    define(
        "snapshot.create",
        "export",
        "path",
        "将当前原生设计另存为恢复点，保留原文档路径和撤销状态",
    );
    define(
        "snapshot.restore",
        "session",
        "path name?",
        "在新标签恢复独立副本，不沿用源文档身份或关联",
    );
    describe_history(&mut define);
    define("view.describe", "read", "", "读取正在运行的桌面视口和选区");
    define("view.capture", "read", "", "读取桌面二维画布状态和 PNG");
    define(
        "edit.propose",
        "session",
        "document_id expected_revision method params",
        "向桌面提交待审批提案，内部参数使用 --arguments",
    );
    list
}

pub fn target(p: &Value) -> Value {
    let mut args = json!({});
    for field in ["document_id", "expected_revision"] {
        if let Some(v) = p.get(field) {
            args[field] = v.clone();
        }
    }
    args
}
pub fn text<'a>(p: &'a Value, key: &str) -> Result<&'a str, String> {
    p[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("缺少 {key}"))
}
pub fn store(path: &Path, data: &Value) -> Result<(), String> {
    let mut f = tempfile::NamedTempFile::new_in(
        path.parent()
            .filter(|x| !x.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )
    .map_err(|e| e.to_string())?;
    {
        let mut writer = BufWriter::new(f.as_file_mut());
        serde_json::to_writer(&mut writer, data).map_err(|e| e.to_string())?;
        writer.flush().map_err(|e| e.to_string())?;
    }
    f.persist_noclobber(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(())
}
fn renderer() -> PathBuf {
    env::var_os("PCBCRAFT_RENDERER").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../frontend/scripts/headless-render.mjs"),
        PathBuf::from,
    )
}

pub fn stickhub() -> Option<PathBuf> {
    let board = "corpus/boards/StickHub.kicad_pcb";
    [
        env::var_os("PCBCRAFT_STICKHUB").map(PathBuf::from),
        env::current_dir().ok().map(|dir| dir.join(board)),
        Some(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(board),
        ),
    ]
    .into_iter()
    .flatten()
    .find(|path| path.is_file())
}

pub fn system_info() -> Value {
    let entry = renderer();
    json!({
        "version":env!("CARGO_PKG_VERSION"),"renderer":entry,"renderer_installed":entry.is_file(),
        "os":env::consts::OS,"arch":env::consts::ARCH,"stickhub":stickhub().is_some(),
        "file_preferences":env::var_os("PCBCRAFT_PREFERENCES").is_some()
    })
}

fn read_report(p: &mut Value, key: &str) -> Result<(), String> {
    if let Some(path) = p[key].as_str().filter(|s| s.starts_with('@')) {
        p[key] = commands::input(path)?;
    }
    Ok(())
}

pub fn measure(p: &Value) -> Result<Value, String> {
    let delta = |axis: &str| {
        let coord = |key: &str| {
            p[key][axis]
                .as_i64()
                .ok_or_else(|| format!("{key}.{axis} 需要整数纳米"))
        };
        coord("end")?
            .checked_sub(coord("start")?)
            .ok_or("测量范围溢出".to_string())
    };
    let (dx, dy) = (delta("x")?, delta("y")?);
    let length = (dx as f64).hypot(dy as f64);
    Ok(
        json!({"dx_nm":dx,"dy_nm":dy,"length_nm":length,"length_mm":length/1e6,
        "length_mil":length/25400.0,"angle_deg":(dy as f64).atan2(dx as f64).to_degrees()}),
    )
}

pub fn compare(mut p: Value) -> Result<Value, String> {
    for key in ["before", "after"] {
        read_report(&mut p, key)?;
    }
    comparison::compare(&p)
}

pub fn snapshot(method: &str, doc: &Value, mut p: Value) -> Result<Value, String> {
    match method {
        "query.pick" | "query.region" | "render.2d" => return scene::request(method, doc, &p),
        "snapshot.create" => {
            if !matches!(doc["kind"].as_str(), Some("sch" | "pcb"))
                || doc["data"]["imported_kicad"] == true
            {
                return Err("恢复点仅支持原生 PCB 和原理图".into());
            }
            let path = Path::new(text(&p, "path")?);
            let snapshot = json!({"format":"pcbcraft.design","version":1,"name":doc["name"],"kind":doc["kind"],"revision":doc["revision"],"data":doc["data"]});
            store(path, &snapshot)?;
            return Ok(json!({"path":path,"revision":doc["revision"],"document_id":doc["id"]}));
        }
        _ => {}
    }
    read_report(&mut p, "report")?;
    let hash = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&doc["data"]).map_err(|e| e.to_string())?)
    );
    if let Some(report) = p.get("report") {
        if let Some(digest) = report.get("board_data_sha256") {
            if digest != &hash {
                return Err("仿真报告与当前板图指纹不一致，请重新求解".into());
            }
        } else if report["document_id"] != doc["id"] || report["revision"] != doc["revision"] {
            return Err("仿真报告修订不匹配".into());
        }
    }
    p["path"] = json!(std::path::absolute(text(&p, "path")?).map_err(|e| e.to_string())?);
    let script = renderer();
    if !script.is_file() {
        return Err("缺少离屏渲染脚本，请设置 PCBCRAFT_RENDERER".into());
    }
    let mut child = Command::new("node")
        .arg(script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("未能启动 Node 离屏渲染器: {e}"))?;
    let req = json!({"method":method,"document":doc,"params":p,"board_data_sha256":hash});
    let sent = {
        let mut writer = BufWriter::new(child.stdin.take().unwrap());
        serde_json::to_writer(&mut writer, &req)
            .map_err(|e| e.to_string())
            .and_then(|()| writer.flush().map_err(|e| e.to_string()))
    };
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "离屏渲染失败 {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    sent?;
    serde_json::from_slice(&output.stdout).map_err(|e| format!("无效的渲染结果 {e}"))
}
