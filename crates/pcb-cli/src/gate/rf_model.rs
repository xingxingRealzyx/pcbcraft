//! One-way export of the *saved copper* to the independent `EMCraft` PCB solver.
//! Preserve board coordinates (translation only), use an explicit bare-board
//! drive plane, and carry all modelling assumptions beside the solver input.
use clipper2_rust::{self as clip, Point64};
use pcb_session::design::stackup;
use serde_json::{Value, json};
pub(super) mod artwork;
#[cfg(test)]
mod tests;

type Result<T> = std::result::Result<T, String>;

fn number(v: &Value, key: &str) -> Result<f64> {
    v[key].as_f64().ok_or_else(|| format!("缺少数值 {key}"))
}

fn nm(v: &Value, key: &str) -> Result<i64> {
    v[key]
        .as_i64()
        .filter(|x| x.unsigned_abs() < (1 << 48))
        .ok_or_else(|| format!("缺少或越界的纳米坐标 {key}"))
}

fn mm(n: i64) -> f64 {
    n as f64 / 1_000_000.0
}

fn center(o: &Value) -> Result<Point64> {
    Ok(Point64::new(nm(o, "x")?, nm(o, "y")?))
}

fn xy(p: Point64, origin: Point64) -> [f64; 2] {
    [mm(p.x - origin.x), mm(p.y - origin.y)]
}

fn unique<'a>(objects: &'a [Value], kind: &str, name: Option<&str>) -> Result<&'a Value> {
    let mut matches = objects
        .iter()
        .filter(|o| o["type"] == kind && name.is_none_or(|key| o["name"] == key));
    matches
        .next()
        .filter(|_| matches.next().is_none())
        .ok_or_else(|| format!("缺少或重复的 {kind} {}", name.unwrap_or("")))
}

fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("缺少 {key}"))
}

struct Stack {
    layers: Vec<String>,
    z: Vec<f64>,
    origin: Point64,
    size: [f64; 2],
    dielectrics: Vec<Value>,
    copper_um: f64,
    rectangular: bool,
    mixed_copper: bool,
}

impl Stack {
    fn new(data: &Value, outline: &Value, tan: f64) -> Result<Self> {
        let contour = artwork::ring(&outline["points"])?;
        let bounds = clip::get_bounds_path(&contour);
        let origin = Point64::new(bounds.left, bounds.top);
        let size = xy(Point64::new(bounds.right, bounds.bottom), origin);
        let rectangular = (clip::area(&contour).abs() / 1e12 - size[0] * size[1]).abs() < 1e-8;
        let layers = stackup::names(data);
        if !(2..=32).contains(&layers.len()) || !size.iter().all(|v| (1.0..=300.0).contains(v)) {
            return Err("EMCraft 需要 2–32 个铜层和 1–300 mm 的板框".into());
        }
        let raw = data["layers"].as_array().ok_or("缺少叠层")?;
        let mut z = Vec::new();
        let mut dielectrics = Vec::new();
        let mut mixed_copper = false;
        let mut copper_um = 0.0;
        for (i, layer) in layers.iter().enumerate() {
            let row = raw
                .iter()
                .find(|r| r["name"].as_str().and_then(|n| stackup::index(n, &layers)) == Some(i))
                .ok_or_else(|| format!("缺少 {layer} 层参数"))?;
            let depth = mm(nm(row, "z_nm")?);
            let foil = nm(row, "copper_nm")? as f64 / 1000.;
            if foil <= 0.0 {
                return Err(format!("{layer} 铜厚应大于零"));
            }
            if i == 0 {
                if depth != 0. {
                    return Err("顶层深度应为零".into());
                }
                copper_um = foil;
            } else {
                mixed_copper |= (foil - copper_um).abs() > 1e-9;
                let thickness = depth - z[i - 1];
                let er = number(row, "er")?;
                if thickness < 0.035 - 1e-9 || !(1.0..=25.).contains(&er) {
                    return Err(format!("{layer} 的层距或介电常数超出范围"));
                }
                dielectrics.push(json!({"name":format!("{} to {layer}",layers[i-1]),"thickness_mm":thickness,"er":er,"loss_tangent":tan}));
            }
            z.push(depth);
        }
        if z.last().copied() != Some(mm(nm(data, "board_thickness_nm")?)) {
            return Err("底层深度必须与板厚一致".into());
        }
        Ok(Self {
            layers,
            z,
            origin,
            size,
            dielectrics,
            copper_um,
            rectangular,
            mixed_copper,
        })
    }

    fn span(&self, o: &Value) -> Result<(usize, usize)> {
        stackup::span(o, &self.layers).ok_or_else(|| format!("无法确定图元 {} 的层跨度", o["id"]))
    }

    fn components(&self, objects: &[Value], config: &Value) -> Result<Vec<Value>> {
        let Some(components) = config.get("components") else {
            return Ok(vec![]);
        };
        let rows = components
            .as_array()
            .filter(|arr| arr.len() <= 128)
            .ok_or("components 应为不超过 128 项的数组")?;
        let mut parts = vec![];
        for c in rows {
            let name = text(c, "reference")?;
            let fp = unique(objects, "footprint", Some(name))?;
            let parent = text(fp, "id")?;
            let pads: Vec<_> = objects
                .iter()
                .filter(|o| o["type"] == "pad" && o["parent"] == parent)
                .collect();
            if fp["dnp"] == true
                || pads.len() != 2
                || pads.iter().any(|p| p["mount"] != "smd")
                || parts.iter().any(|p: &Value| p["name"] == name)
            {
                return Err(format!("{name} 必须为已装配的两脚贴片，且不能重复"));
            }
            let (i, j) = self.span(pads[0])?;
            if i != j || self.span(pads[1])? != (i, j) {
                return Err(format!("{name} 的两脚必须同层"));
            }
            let (a, b) = (center(pads[0])?, center(pads[1])?);
            if (a.x == b.x) == (a.y == b.y) {
                return Err(format!("{name} 仅支持水平或垂直贴装"));
            }
            parts.push(json!({"name":name,"depth_mm":self.z[i],"a_mm":xy(a,self.origin),"b_mm":xy(b,self.origin),
                "r_ohm":number(c,"r_ohm")?,"l_nh":number(c,"l_nh")?,"c_pf":number(c,"c_pf")?}));
        }
        Ok(parts)
    }
}

pub(super) fn export(board: &Value, config: &Value) -> Result<(Value, Value)> {
    let data = &board["data"];
    let objects = data["objects"].as_array().ok_or("缺少原生 PCB 图元")?;
    let net = text(config, "net")?;
    let signal = unique(objects, "pad", Some(text(config, "signal_pad")?))?;
    let reference = unique(objects, "pad", Some(text(config, "reference_pad")?))?;
    let ground = text(reference, "net")?;
    if signal["net"] != net
        || reference["plated"] == false && reference["drill"].as_i64().unwrap_or(0) > 0
        || reference["mount"] == "np_thru_hole"
        || net == ground
        || !objects
            .iter()
            .any(|o| o["type"] == "track" && o["net"] == net)
    {
        return Err("信号端必须接到指定射频走线，参考引脚必须属于独立网络".into());
    }
    let tan = if config.get("loss_tangent").is_some() {
        number(config, "loss_tangent")?
    } else {
        0.02
    };
    let stack = Stack::new(data, unique(objects, "outline", None)?, tan)?;
    if stack.span(signal)? != (0, 0) || signal["mount"] != "smd" {
        return Err("垂直馈电需要顶层贴片焊盘".into());
    }
    let port = center(signal)?;
    let width = if config.get("port_width_mm").is_some() {
        number(config, "port_width_mm")?
    } else {
        0.16
    };
    let copper = artwork::convert(&stack, objects, ground, port, width)?;
    let index = if let Some(name) = config.get("reference_layer") {
        stackup::index(
            name.as_str().ok_or("reference_layer 必须是铜层名")?,
            &stack.layers,
        )
        .ok_or("参考层未定义")?
    } else {
        copper
            .reference
            .ok_or("信号端正下方没有同参考脚网络的已填充铜面")?
    };
    if Some(index) != copper.reference {
        return Err("指定参考层必须是信号端正下方的首个连续参考铜面".into());
    }
    let name = format!("PCB antenna · {net}")
        .chars()
        .take(90)
        .collect::<String>();
    let components = stack.components(objects, config)?;
    let notes = json!({
        "format":"pcbcraft.emcraft-export/1","scope":"board_copper_screening","origin_nm":[stack.origin.x,stack.origin.y],
        "port":{"signal_pad":signal["name"],"net":net,"reference_pad":reference["name"],"reference_net":ground,"reference_layer":stack.layers[index],"vertical":true},
        "layer_count":stack.layers.len(),"copper":copper.notes,
        "rectangular_substrate_approximation":!stack.rectangular,"uniform_copper_approximation":stack.mixed_copper,
        "loss_tangent_assumed":config.get("loss_tangent").is_none(),
        "modeled_components":components.len(),"physical_footprints":objects.iter().filter(|o|o["type"]=="footprint" && o["dnp"]!=true).count(),
        "limitations":[
            "单端垂直激励位于信号焊盘与其正下方的参考面之间，参考焊盘只用于识别参考网络。",
            "介质按外接矩形与铜层中心距建模，不扣机械孔和缺角。铜箔采用顶层厚度和 58 MS/m 电导率，未计阻焊、表面粗糙度或镀层。",
            "过孔和插针焊盘按实心金属柱近似，槽孔按短径折算。只建模显式指定的双端 RLC，不含芯片封装、其他器件、连接器实体、外壳或线缆。",
            "模型用于数值筛查，须独立检查网格连通性、收敛性和实板匹配。"
        ]
    });
    let model = json!({
        "format":"emcraft/1","model":"pcb_fdtd","name":name,
        "substrate":{"width_mm":stack.size[0],"height_mm":stack.size[1],"thickness_mm":stack.z.last(),
            "reference_depth_mm":stack.z[index],"er":stack.dielectrics[0]["er"],"loss_tangent":tan},
        "top_mm":[],"bottom_mm":[],"shorts_mm":[],"layers":copper.layers,"vias_mm":copper.vias,
        "fabrication":{"dielectrics":stack.dielectrics,"copper":{"thickness_um":stack.copper_um,"conductivity_s_m":58e6}},
        "components":components,"port_mm":xy(port,stack.origin),"port_width_mm":width,
        "mesh":config["mesh"].as_str().unwrap_or("preview"),"z0_ohm":number(config,"reference_ohm")?,
        "start_mhz":number(config,"start_mhz")?,"stop_mhz":number(config,"stop_mhz")?,
        "target_mhz":number(config,"target_mhz")?,"points":config["points"].as_u64().ok_or("缺少扫频点数")?
    });
    Ok((model, notes))
}
