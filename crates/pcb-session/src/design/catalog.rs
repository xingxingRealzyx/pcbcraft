//! Native command discovery for [`DesignSession::request`](super::DesignSession::request).
//!
//! This is descriptive metadata. Each handler remains responsible for validating
//! the document, the argument values and all conditional requirements.
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
enum Effect {
    Read,
    Session,
    Edit,
    File,
    Export,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
enum Preview {
    None,
    Optional,
    Required,
    Default,
    Format,
    Only,
}

use Effect::{Edit, Export, File, Read, Session};
use Preview::{Default, Format, None as No, Only, Optional, Required};

// Each entry contains the method, effect, preview mode, parameters and help.
// A trailing ? marks optional or conditionally required parameters.
type Entry = (&'static str, Effect, Preview, &'static str, &'static str);

#[rustfmt::skip]
const WORKSPACE: &[Entry] = &[
    ("application.list", Read, No, "part_id?", "读取当前正式库的应用设计"),
    ("parts.bodies", File, Default, "path? remove? preview? expected_sha256? expected_current?", "查询、预览或应用与当前发布库指纹匹配的本机 STEP 补充包，remove 仅解除关联，已保存工程不变"),
    ("parts.sync", File, No, "", "从自有 GitHub 发布仓库同步器件库，失败时保留上次版本"),
    ("parts.build", Export, No, "path library_id items", "将立创 EDA、KiCad 及原生器件编为待审核的 IntLib 或单件 PcbPart，不启用"),
    ("parts.export", Export, No, "part_id path expected_model_key?", "从自有库导出单件原生 PcbPart"),
    ("parts.install", File, Required, "path preview expected_sha256? expected_current?", "仅限隔离测试环境，预览或安装 IntLib"),
    ("parts.import", Read, Required, "format? part_id? path? symbol_path? symbol_name? footprint_path? land_reference_path? footprint_part_id? name? prefix? value? origin? mapping? preview", "预览器件、引脚映射和原厂封装尺寸对照，必须 preview=true"),
    ("project.requirements", Read, No, "brief?", "在画板前收集八类需求，返回完整草稿、待确认问题与确认指纹。通过 policy.brief 传给任务与计划"),
    ("workspace.get", Read, No, "", "读取活动文档标识及所有文档的当前快照"),
    ("preferences.get", Read, No, "path", "读取指定 JSON 偏好文件，文件不存在时返回默认值"),
    ("preferences.set", File, No, "path changes", "校验并合并指定偏好字段，快捷键 keys 可按动作逐项修改"),
    ("preferences.reset", File, No, "path", "将指定偏好文件恢复为默认值，拒绝覆盖损坏文件"),
    ("project.create", Session, No, "name template unit? layer_count? layers? board_thickness_nm? brief?", "按 sheet、two_layer、multi_layer 或 multi_sheet 模板创建工程，PCB 支持 2 至 64 偶数层，单位可选 mm 或 mil"),
    ("document.new", Session, No, "kind name? layer_count? layers? board_thickness_nm?", "新建 sch、pcb、schlib、pcblib、libpkg 或 dblib 文档，PCB 支持 2 至 64 偶数层"),
    ("document.open", Session, No, "path", "打开设计文件并切换到对应文档"),
    ("document.recover_copy", Session, No, "kind name data", "将原生 sch 或 pcb 快照恢复为与原工程断开关联的副本"),
];

// Document methods accept an optional target and revision guard. Without a
// target they use the active document, where required by the handler.
#[rustfmt::skip]
const DOCUMENT: &[Entry] = &[
    ("project.link_board", Edit, Default, "board_id board_revision expected_revision preview?", "核对原理图及板图修订号，默认预览重连，preview=false 时写入关联"),
    ("document.activate", Session, No, "id? include_documents?", "激活指定文档，include_documents=false 时省略完整文档列表"),
    ("document.get", Read, No, "id?", "读取单个文档快照，含修订号和未保存状态"),
    ("document.close", Session, No, "id? discard?", "关闭文档，丢弃未保存更改需指定 discard=true"),
    ("document.summary", Read, No, "", "读取文档概况和对象统计"),
    ("document.compare", Read, No, "scope? baseline_id? baseline_revision? review?", "按对象和属性对比已保存版本或同类已打开文档。scope=project 对比工程内已打开图纸各自的已保存基准，以双方内容指纹校验评审备注"),
    ("document.validate", Read, No, "", "按文档类型执行原生校验并列出诊断"),
    ("document.save", File, No, "path? overwrite?", "将文档写入磁盘，首次保存需要 path"),
    ("document.save_as", File, No, "path overwrite?", "将文档另存到指定路径"),
    ("document.undo", Edit, No, "", "撤销该文档最近一次编辑"),
    ("document.redo", Edit, No, "", "重做该文档最近一次撤销的编辑"),
    ("document.configure", Edit, No, "changes", "更新文档配置"),
    ("document.rules", Edit, No, "rules", "替换文档设计规则"),
    ("document.import_rules", Edit, Default, "path preview? expected_fingerprint?", "从规则 JSON 文件预览完整规则替换，应用需预览的 expected_revision 与 expected_fingerprint"),
    ("document.clipboard_copy", Session, No, "ids", "复制所选对象及其依赖到会话剪贴板"),
    ("document.clipboard_paste", Edit, No, "clipboard_id? dx? dy?", "按偏移粘贴剪贴板内容，传 clipboard_id 可核对来源"),
    ("edit.preview", Read, Only, "method params", "预览对象增删改、文档配置或规则变更，params 为目标方法的参数对象"),
    ("query.find", Read, No, "text? type? net? layer? parent? offset? limit?", "按文本和对象属性筛选，分页返回匹配对象"),
    ("object.list", Read, No, "", "列出当前文档的全部设计对象"),
    ("object.get", Read, No, "id", "按 ID 读取单个设计对象"),
    ("object.add", Edit, No, "object", "新增一个设计对象"),
    ("object.add_many", Edit, No, "objects", "在一次编辑中新增多个对象"),
    ("object.update", Edit, No, "id changes", "按 ID 修改对象属性"),
    ("object.update_many", Edit, No, "updates", "在一次编辑中应用多组 id 和 changes"),
    ("object.remove", Edit, No, "id", "按 ID 删除对象"),
    ("object.remove_many", Edit, No, "ids", "在一次编辑中删除多个对象"),

    ("application.instances", Read, No, "", "列出文档内的应用设计和工况快照"),
    ("application.preview", Read, No, "template inputs? prefix? nets? x? y? rotation?", "计算外围参数、选件、接线与相对布局，返回预览指纹"),
    ("application.instantiate", Edit, No, "template inputs? prefix? nets? x? y? rotation? preview_key expected_revision", "按复核模板在原理图一次放置自有库器件及网络"),
    ("application.layout", Edit, No, "template inputs? prefix? nets? x? y? rotation? preview_key expected_revision", "将未布线的应用区域放到已预览的位置"),
    ("application.audit", Read, No, "template? inputs? prefix? nets? x? y? rotation?", "按实际引脚、器件和铜路复验一个或全部应用设计"),
    ("application.route", Edit, Default, "id prefix? mode? grid_nm? preview? preview_key?", "按实际应用网络优先试布去耦和开关路径，或回放已复核的参考铜线"),
    ("application.capture", Read, No, "id prefix?", "提取当前 PCB 应用区域的相对布局和布线，作为待复核版本"),
    ("parts.list", Read, No, "query? category?", "按分类目录及其子目录筛选自有器件库，空格分隔的关键词可跨字段匹配"),
    ("parts.audit", Read, No, "", "按位号追溯原理图与 PCB 的模型包、基线及五类资源"),
    ("parts.inspect", Read, No, "part_id", "查看器件的符号、封装与引脚映射"),
    ("parts.place", Edit, No, "part_id reference? value? x? y? expected_model_key?", "按器件标识在文档中放置实例"),
    ("parts.bind", Edit, Required, "id part_id value? preview expected_model_key?", "核对已有实例的引脚并补绑定器件，提交需提供 expected_revision"),

    ("sheet.place_component", Edit, No, "library_id component_id reference x y value?", "仅允许从与自有库完全一致的集成库放置器件"),
    ("sheet.channels", Edit, Default, "source_id? group count x? y? dx? dy? ports? preview? expected_fingerprint?", "预览或应用子原理图通道，坐标和步距为纳米，端口名可用 {n} 展开。更新同名组，count=0 移除。应用需确认修订及预览指纹"),
    ("sheet.variants", Edit, Default, "action? name? dnp? preview? expected_fingerprint?", "列出、预览、保存、切换或删除装配变体。action 取 list/save/apply/delete，dnp 使用位号数组，应用需确认修订及预览指纹"),
    ("sheet.model_preflight", Read, No, "reference source entry_point?", "只读检查 SPICE 文本的结构和指定器件的引脚网络。source 为 UTF-8 文本，不读取路径、不执行、不入库"),
    ("sheet.model_coverage", Read, No, "references?", "按位号复核当前自有库、标称元件、已复核 SPICE 子电路及实际引脚连接，报告缺项"),
    ("sheet.erc", Read, No, "", "执行原理图电气规则检查"),
    ("sheet.simulate", Read, Default, "drive ground analysis probes references? supply? study? preview? expected_fingerprint?", "按自有库标称值和已复核模型预检电路，支持辅助供电、交流偏置、噪声频谱与带内 RMS。工作点、直流、交流和瞬态可做参数扫描、容差角点与蒙特卡洛。局部、SPICE 或参数研究须确认预检指纹"),
    ("sheet.netlist", Export, No, "path?", "生成原理图网表，指定 path 时另写文件"),
    ("sheet.bom", Export, No, "path?", "生成物料清单，指定 path 时另写文件"),
    ("sheet.export", Export, No, "format path engine?", "导出 kicad、erc、pdf 或 svg 格式的原理图或报告"),
    ("sheet.to_pcb", Session, No, "layer_count? layers? board_thickness_nm? brief?", "根据原理图创建关联的 PCB 文档，2 至 64 偶数层"),
    ("sheet.eco", Read, Only, "board_id board_revision?", "预览原理图到目标 PCB 的工程变更及双方修订号"),
    ("sheet.apply_eco", Edit, No, "board_id board_revision expected_revision", "将工程变更应用到目标 PCB，expected_revision 取自预览的 sheet_revision"),
];

#[rustfmt::skip]
const BOARD: &[Entry] = &[
    ("task.create", Session, No, "objective policy? expected_revision", "建立原生 PCB 设计任务，policy 指定权限范围、差分、预算、goal、simulations 和 aesthetic_target"),
    ("task.auto", Session, Only, "task_id? objective? policy? steps? review?", "可用 policy.power_distribution 比较供电方案，按 policy.simulations 与外观目标评审布局和布线，默认满足余量即停止。继续已有任务须传 task_id"),
    ("task.next", Read, No, "", "查询任务阶段、基线、候选差异、热点及下一步"),
    ("task.trial", Session, Only, "task_id name updates? remove_ids? add? pdn?", "从相同基线试验布局与走线变更，重铺、检查、仿真并记录候选，不改变主板"),
    ("task.review", Session, No, "task_id", "检查探索覆盖，比较合格方案并生成采纳指纹"),
    ("task.adopt", Edit, No, "task_id candidate_id expected_revision expected_fingerprint", "重新验证并以一次可撤销编辑采纳推荐方案"),
    ("task.cancel", Session, No, "task_id", "结束设计任务并保留当前主板"),
    ("task.checkpoint", Read, No, "task_id", "读取可恢复的任务配置及候选操作记录，不含已授予的采纳资格"),
    ("task.resume", Session, No, "checkpoint expected_revision", "对相同基线重放任务记录，重新计算每个候选并重新评审"),
    ("board.array_placements", Read, No, "part_id", "按库料号核验原生板上的阵元，输出封装原点、面别、旋转和未装位号供 ArrayCraft 使用"),
    ("board.stackup", Read, No, "", "按物理顺序读取铜层、层间距、层用途、铜厚和介电常数"),
    ("board.set_stackup", Edit, Optional, "layer_count? layers? board_thickness_nm? preview?", "修改 2 至 64 偶数层原生叠层，拒绝移除使用中的铜层"),
    ("board.routing_report", Read, No, "net? nets?", "逐网络导出长度、过孔、转角、线宽分布和走线坐标"),
    ("board.routing_audit", Read, No, "net? nets?", "复核逐网质量、DRC、连通性、参考铜和例外"),
    ("board.routing_plan", Read, No, "rules? template?", "按当前设计和可选规则草稿检查布线工序、总线和去耦回路"),
    ("board.impedance", Read, No, "target_ohm layer net? negative_net? gap? tolerance_pct? reference_layer? height? thickness? er? rules?", "按制造规则及铜层反算单端或差分微带线宽，返回候选作用域"),
    ("board.route_bus", Edit, Required, "group preview expected_fingerprint? width? layer?", "按匹配组试布整束总线，应用需要预览版本和指纹"),
    ("board.beautify", Edit, Required, "preview expected_fingerprint? net? nets? simulations?", "预览或应用走线整理，复核连接、DRC 和指定的仿真工况"),
    ("board.optimize_topology", Edit, Required, "preview expected_fingerprint? net? nets? simulations?", "优化绕行或折返，应用需要预览版本和指纹"),
    ("board.teardrops", Edit, Optional, "enabled? targets? nets? length? width_ratio? preview? include_geometry?", "生成、更新或关闭原生泪滴补强铜"),
    ("board.analysis", Read, No, "layer? reference_layer? width? gap? height? er? thickness?", "按铜层和介质参数分析走线阻抗"),
    ("board.connectivity", Read, No, "", "分析板上网络的连通性与未连接位置"),
    ("board.drc", Read, No, "engine?", "以 pcbcraft 或 kicad-cli 引擎执行 PCB 规则检查"),
    ("board.panel", Export, Default, "rows? columns? gap? rail? bridge? drill? process? preview? expected_fingerprint? path?", "预检拼板与制造图，导出需提供预检指纹及新目录"),
    ("board.export", Export, Format, "format path? engine? strict? preview? block_warnings? preview_sha256? manufacturing? previous_manifest?", "导出 kicad、gerber、drill、position、svg、step 或 release。release 可用 manufacturing.profile=jlcpcb 和 previous_manifest 对比，需 preview 和 block_warnings，写包需预览的 preview_sha256 和 expected_revision。所有写出均需 path"),
    ("board.rules_report", Read, No, "net layer? rules?", "解析指定网络与层的有效规则，可传入规则草案"),
    ("board.width_review", Read, No, "net", "分析指定网络的连续线宽、缩颈及宽度变化"),
    ("board.width_trial", Edit, Required, "net preview expected_fingerprint? layer? rules? width_nm? object_ids? widen_only? moves?", "试算批量改宽及相邻折点移动，应用时需 expected_revision，可用 expected_fingerprint 校验预览"),
    ("board.route", Edit, Optional, "start end style? target_ohm? tolerance_pct? reference_layer? width? width_source? width_locked? inherit_id? clearance? layer? net? preview? waypoints? mode? via_diameter? via_drill? via_type?", "按端点及途经点布线。电源和地网默认绕障并优先留额外空间，power_clearance_relaxed 报告放弃余量；显式 direct 按指定路径。先查询规则并预览，指定 width 和 width_locked 可保持等宽；失败时不要擅自缩宽"),
    ("board.drag_tracks", Edit, Optional, "ids dx dy handle? style? preview? allow_partial? shove_vias?", "拖动走线并处理邻线推挤。部分位移仅限预览，提交时使用预览返回的实际位移"),
    ("board.reroute_track", Edit, Required, "id dx dy preview style? expected_fingerprint?", "按照目标位移局部重布走线，应用时需 expected_revision 和 expected_fingerprint"),
    ("board.cleanup", Edit, Optional, "nets? preview?", "对所选网络或整板清理冗余走线"),
    ("board.outline", Edit, Optional, "points? x? y? w? h? radius? rotation? board_thickness_nm? preview?", "通过多边形 points 或矩形宽高 w、h 设置板框和板厚，矩形 rotation 以度计"),
    ("board.pour", Edit, Optional, "net? layer? points? clearance? min_thickness? priority? thermal? zone_id? remove_islands? preview? include_geometry?", "按网络和边界覆铜，省略 net 时重填现有覆铜，可返回几何数据"),
    ("board.stitch", Edit, Optional, "net layer? end_layer? via_type? diameter? drill? pitch? x? y? w? h? preview?", "在指定区域布设缝合过孔"),
    ("board.move_via", Edit, Optional, "id dx? dy? preview?", "按偏移移动过孔及关联走线，dx 或 dy 至少一项非零"),
    ("board.pair_path", Read, No, "signal_net from_pad to_pad negative_net negative_from_pad negative_to_pad", "复核两条网络指定端点的主路径、支路长度、孔深与估算时延，不替代板级 DRC 或 SI 分析"),
    ("board.route_pair", Edit, Optional, "ids layer? width? gap? detour_layer? max_transitions? via_diameter? via_drill? target_ohm? tolerance_pct? reference_layer? preview?", "按正线两端、负线两端顺序提供四个焊盘 ID 进行差分布线"),
    ("board.tune", Edit, Optional, "id length amplitude? pitch? side? position_pct? preview?", "按目标长度对走线进行蛇形调长"),
    ("board.autoroute", Edit, Optional, "nets? power_first? staged? limit? width? algorithm? grid_nm? detour_layer? max_transitions? via_diameter? via_drill? preview?", "使用 grid 或 walkaround 自动布线。电源网先查询规则并预览，指定 width 保持等宽；失败应检查规则与路径，不要擅自缩宽"),
    ("board.simulate", Read, No,
        "mode? backend? signal_net? from_pad? to_pad? negative_net? negative_from_pad? negative_to_pad? \
         er? copper_um? dielectric_mm? driver_model? receiver_model? require_overshoot? source_ohm? load_ohm? load_pf? rise_ns? step_v? \
         max_overshoot_pct? max_skew_ps? net? source? loads? pi_model? sheet_cells? ambient_c? convection_w_m2k? heat_sources? max_drop_mv? max_temp_c? probe_mm? probe_samples? \
         signal_current_ma? max_field_ut? via_plating_um? duration_s? frames? \
         copper_temp_c? electrothermal? rail_cases? \
         rail_loads? rail_links? rail_min_width_nm? rail_rise_c? signal_cases? signal_include? signal_exclude? coupling_gap_mm? coupling_length_mm? \
         branch_load_pf? ground_net? ground_source? ground_loads? ground_limit_mv? pdn?",
        "运行 si、pi、emc、thermal、board、rails、sweep、ground、pdn 或 all 仿真，计算后端可选 auto、cpu 或 metal"),
    ("board.optimize_power", Edit, Required,
        "preview expected_fingerprint? tighten_continuity? backend? heat_sources? max_temp_c? ambient_c? convection_w_m2k? electrothermal? reroute? \
         reroute_width_nm? \
         grid_nm? via_diameter? via_drill? nets? net? source? loads? max_drop_mv? copper_um? \
         via_plating_um? rail_cases? rail_loads? rail_links? rail_min_width_nm? rail_rise_c? copper_temp_c? \
         ground_net? ground_loads? ground_source? ground_limit_mv? signal_net? signal_cases?",
        "优化供电走线并复核电气与热约束。应用需 expected_revision，启用 tighten_continuity 时还需 expected_fingerprint"),
];

#[rustfmt::skip]
const LIBRARY: &[Entry] = &[
    ("database.inspect", Read, No, "table?", "读取数据库库表及字段信息"),
    ("database.query", Read, No, "table? field? text? limit? offset?", "按指定字段检索数据库元件记录"),
    ("database.bind", Edit, No, "table mpn symbol footprint", "配置物料编码、符号和封装的列映射"),
    ("database.connect", Edit, No, "path", "将数据库库文档连接到指定的 SQLite 文件"),
    ("library.inspect", Read, No, "", "查看库包或集成库的器件索引"),
    ("library.validate", Read, No, "", "核对库资源及符号到封装的映射"),
    ("library.add_source", Edit, No, "path", "向库包加入源库文档"),
    ("library.remove_source", Edit, No, "path", "从库包移除源库引用"),
    ("library.map", Edit, No, "symbol footprint mapping?", "为库包指定符号、封装及引脚映射"),
    ("library.compile", Export, No, "path", "将库包编译成集成库文件，仅允许更新由同一库包生成的文件"),
    ("library.example", Export, No, "path", "写出示例器件库"),
    ("library.extract", Export, No, "path", "将集成库资源解包到指定路径"),
    ("library.assets", Read, No, "", "列出源库文档中的符号或封装"),
    ("library.asset_add", Edit, No, "name", "向源库加入并激活一个空白符号或封装"),
    ("library.asset_select", Edit, No, "asset_id? asset_name? name?", "按 ID 或名称激活库资源"),
    ("library.asset_rename", Edit, No, "new_name asset_id? asset_name? name?", "重命名指定或当前库资源"),
    ("library.asset_remove", Edit, No, "asset_id? asset_name? name?", "移除指定或当前库资源"),
    ("component.get", Read, No, "facet? at? component_id? component? instance_id? asset_id? asset_name? manifest_path? path?", "读取元件模型及指定视图"),
    ("component.sample", Read, No, "facet at component_id? component? instance_id? asset_id? asset_name? manifest_path? path?", "对指定元件的 time 或 freq 视图在数值坐标 at 处采样"),
    ("component.validate", Read, No, "component_id? component? instance_id? asset_id? asset_name? manifest_path? path?", "校验元件模型及其绑定关系"),
    ("component.bind", Edit, No, "manifest_path? facet? path? properties?", "通过 manifest_path 或 facet 和 path 绑定元件模型"),
    ("component.unbind", Edit, No, "facet", "解除指定视图的元件模型绑定"),
];

fn describe(&(method, effect, preview, fields, description): &Entry, document: bool) -> Value {
    let mut params = Vec::new();
    let mut required = Vec::new();
    for field in fields.split_ascii_whitespace() {
        if !field.ends_with('?') {
            required.push(field);
        }
        params.push(field.trim_end_matches('?'));
    }
    if document {
        params.push("document_id");
        if !required.contains(&"expected_revision") {
            params.push("expected_revision");
        }
    }
    json!({ "method":method, "description":description, "params":params, "required":required,
            "effect":effect, "preview":preview })
}

/// Return the discoverable native commands in lexical order, aliases included.
#[must_use]
pub fn methods() -> Value {
    let mut commands: Vec<_> = WORKSPACE
        .iter()
        .map(|entry| describe(entry, false))
        .collect();
    for entry in DOCUMENT.iter().chain(BOARD).chain(LIBRARY) {
        let command = describe(entry, true);
        if entry.0 == "library.assets" {
            for method in ["library.asset_list", "library.assets/list"] {
                let mut alias = command.clone();
                alias["method"] = json!(method);
                alias["alias_of"] = json!(entry.0);
                commands.push(alias);
            }
        }
        commands.push(command);
    }
    commands.sort_unstable_by(|a, b| a["method"].as_str().cmp(&b["method"].as_str()));
    Value::Array(commands)
}

#[cfg(test)]
mod tests;
