//! 数据模型。
//!
//! 两条来自 `FORMAT.md` 的硬约束在这一层落地：
//!
//! - **F4**：整数纳米坐标，零浮点。浮点在布尔运算和 DRC 里会静默出错。
//! - **F1**：每个实体有稳定 UUIDv7，身份不依赖位置。这是语义 merge 的前提。
//!
//! 本 crate 不依赖任何其他内部 crate。
//!
//! 文档里频繁出现 `KiCad` 这类产品名，会被 `doc_markdown` 判成标识符，故此关闭。

#![allow(clippy::doc_markdown)]

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// 纳米整数坐标。
///
/// 全项目唯一的长度单位。禁止在几何计算中使用 `f32` / `f64`。
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Nm(pub i64);

impl Nm {
    /// 零点。
    pub const ZERO: Self = Self(0);

    /// 取原始整数值。
    #[must_use]
    pub const fn raw(self) -> i64 {
        self.0
    }
}

impl std::ops::Add for Nm {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self(self.0 + rhs.0)
    }
}

impl std::ops::Sub for Nm {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self(self.0 - rhs.0)
    }
}

/// 角度，单位千分之一度。
///
/// 90 / 180 / 270 这些常见角度是精确值（`90000` 等），任意角以千分之一度为精度，
/// 避免浮点参与旋转计算（FORMAT.md §5）。
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Angle(pub i32);

impl Angle {
    /// 零度。
    pub const ZERO: Self = Self(0);

    /// 从整度构造。仅用于常量。
    #[must_use]
    pub const fn from_deg(deg: i32) -> Self {
        Self(deg * 1000)
    }

    /// 取千分之一度。
    #[must_use]
    pub const fn millideg(self) -> i32 {
        self.0
    }
}

/// 板面坐标点。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Point {
    /// 横坐标。
    pub x: Nm,
    /// 纵坐标。
    pub y: Nm,
}

impl Point {
    /// 按纳米构造。
    #[must_use]
    pub const fn new(x: i64, y: i64) -> Self {
        Self { x: Nm(x), y: Nm(y) }
    }
}

/// 轴对齐矩形，边界含在内。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rect {
    /// 左下角。
    pub min: Point,
    /// 右上角。
    pub max: Point,
}

impl Rect {
    /// 两点的包围盒，自动排序 min / max。
    #[must_use]
    pub fn from_points(a: Point, b: Point) -> Self {
        Self {
            min: Point {
                x: a.x.min(b.x),
                y: a.y.min(b.y),
            },
            max: Point {
                x: a.x.max(b.x),
                y: a.y.max(b.y),
            },
        }
    }

    /// 宽高。空矩形返回零。
    #[must_use]
    pub fn size(&self) -> (Nm, Nm) {
        (self.max.x - self.min.x, self.max.y - self.min.y)
    }
}

/// 实体稳定标识。
///
/// 用 UUIDv7：时间有序，因此「按 id 排序」与「按创建顺序」大体一致，
/// 新增实体倾向于追加在文件末尾，diff 更小（FORMAT.md F3）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EntityId(pub Uuid);

impl EntityId {
    /// 生成一个新的稳定 id。
    #[must_use]
    pub fn new() -> Self {
        Self(Uuid::now_v7())
    }

    /// 从已有的 UUID 构造（导入时保留源文件的 id）。
    #[must_use]
    pub const fn from_uuid(u: Uuid) -> Self {
        Self(u)
    }
}

impl Default for EntityId {
    fn default() -> Self {
        Self::new()
    }
}

/// 层号。
///
/// **不表达顺序**：它只是源文件里的层标识，KiCad 的编号是 0、4、6、2 这种
/// 非连续的内部编号，按它排序会得到错误的叠层顺序。
///
/// 叠层顺序由 [`Document::layers`] 的**排列位置**表达 —— 导入时保持源文件
/// 的层表顺序（F.Cu → In1 → … → B.Cu → 其他）。
/// 因此这里刻意不实现 `Ord`：排序只能按位置，不能按 id。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LayerId(pub u16);

/// 层的物理类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LayerKind {
    /// 铜箔。
    Copper,
    /// 介质 / 半固化片。
    Dielectric,
    /// 丝印。
    Silkscreen,
    /// 阻焊。
    SolderMask,
    /// 其他（板框、装配、courtyard 等）。
    Other,
}

/// 一层。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layer {
    /// 叠层序号。
    pub id: LayerId,
    /// 显示名，例如 `F.Cu`。
    pub name: String,
    /// 物理类型。
    pub kind: LayerKind,
}

/// 网络。
///
/// KiCad 10 起文件里不再有 net code，网络引用的身份就是名字本身。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Net {
    /// 稳定 id。
    pub id: EntityId,
    /// 网名，例如 `GND` 或 `/CLOCK-RB6`。
    pub name: String,
}

/// 焊盘形状。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PadShape {
    /// 圆形。
    Circle,
    /// 矩形。
    Rect,
    /// 圆角矩形。
    RoundRect,
    /// 椭圆 / 长圆。
    Oval,
    /// 梯形。
    Trapezoid,
    /// 自定义形状。
    Custom,
    /// 未识别的形状，保留原始名。
    Unknown(String),
}

/// 焊盘的电气类型。
///
/// 与形状正交：`thru_hole` + `roundrect` 是常见的通孔焊盘。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PadType {
    /// 贴片。
    Smd,
    /// 通孔（镀铜）。
    ThroughHole,
    /// 非镀通孔，多用于安装孔。
    NpThroughHole,
    /// 连接盘：无钻孔，但仍算电气连接。
    Connect,
    /// 未识别，保留原文。
    Unknown(String),
}

/// 一个焊盘上的钻孔。
///
/// 通孔焊盘必有，贴片焊盘没有。`size` 的两值相等即圆孔，不等即长圆孔。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drill {
    /// 孔径（长 × 短）。
    pub size: (Nm, Nm),
    /// 铜形中心相对钻孔锚点的偏移（焊盘自身坐标系）。
    pub offset: Point,
}

/// 一层引用：具体层，或 `*.Cu` 这类通配。
///
/// 必须保留通配形式：`*.Cu` 无法在导入时展开成具体层（板子可能改层数），
/// 写回时也必须原样写出去，否则通孔焊盘会变成只在某一层上。
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LayerSpec {
    /// 通配写法，例如 `*.Cu`、`*.Mask`、`F&B.Cu`。
    Wildcard(String),
    /// 具体层。
    Layer(LayerId),
}

impl LayerSpec {
    /// 通配的部分。
    #[must_use]
    pub fn wildcard(&self) -> Option<&str> {
        match self {
            LayerSpec::Wildcard(s) => Some(s),
            LayerSpec::Layer(_) => None,
        }
    }
}

/// 复杂焊盘的局部几何参数。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PadGeometry {
    /// 梯形两边的尺寸差。
    pub rect_delta: Option<Point>,
    /// KiCad 的倒角角点名。
    pub chamfer: Vec<String>,
    /// 倒角距离 / 短边，百万分之一。
    pub chamfer_ratio: Option<i64>,
    /// 自定义焊盘的锚形与间距设置。
    pub custom_options: Option<CustomPadOptions>,
    /// 自定义焊盘的局部铜形。
    pub primitives: Option<Vec<PadPrimitive>>,
}

/// 自定义焊盘由锚形和局部图元的并集构成。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomPadOptions {
    /// 矩形锚点；其余为圆形。
    pub rectangular_anchor: bool,
    /// 与覆铜计算间距时使用凸包。
    pub convex_clearance: bool,
}

/// 构成自定义焊盘的一笔几何。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PadPrimitive {
    /// 局部坐标。
    pub kind: GraphicKind,
    /// 边线宽度。
    pub width: Nm,
    /// 是否填充内部。
    pub filled: bool,
}

/// 一个焊盘。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pad {
    /// 稳定 id。
    pub id: EntityId,
    /// 焊盘号，例如 `1`、`A1`。
    pub number: String,
    /// 所属网络。
    pub net: Option<EntityId>,
    /// 电气类型。
    pub r#type: PadType,
    /// 形状。
    pub shape: PadShape,
    /// **相对封装原点**的偏移。
    pub offset: Point,
    /// 焊盘在板面上的绝对方向。
    pub rotation: Angle,
    /// 尺寸（宽 × 高）。
    pub size: (Nm, Nm),
    /// 圆角矩形的圆角比例，单位百万分之一（1e-6）。非圆角矩形为 `None`。
    ///
    /// 用整数存，理由同 FORMAT.md F4：全项目不出现浮点几何。
    pub roundrect_rratio: Option<i64>,
    /// 梯形、倒角与自定义铜形的局部几何。
    #[serde(default)]
    pub geometry: PadGeometry,
    /// 钻孔；`None` 即贴片焊盘。
    pub drill: Option<Drill>,
    /// 所在层。保留源文件的通配写法。
    pub layers: Vec<LayerSpec>,
}

/// 元件上的一个文本字段（位号、值、数据手册链接…）。
///
/// 位置**相对封装原点**，与 [`Pad::offset`] 同一坐标系。
/// 写回 KiCad 时必须有它，否则所有位号会堆在封装原点，丝印压到焊盘上。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Property {
    /// 字段名，例如 `Reference`、`Value`、`Datasheet`。
    pub key: String,
    /// 内容。
    pub value: String,
    /// 相对封装原点的位置。
    pub at: Point,
    /// 旋转。
    pub rotation: Angle,
    /// 所在层；无层的字段只存在于数据里。
    pub layer: Option<LayerId>,
    /// 字高与字宽。
    pub text_size: (Nm, Nm),
    /// 笔画粗细。
    pub text_thickness: Nm,
    /// 是否隐藏（KiCad 的 `(hide yes)`，与 `effects` 同级）。
    pub hidden: bool,
    /// Permit upside-down footprint lettering. Board-level text always uses its given angle.
    #[serde(default)]
    pub unlocked: bool,
    /// 是否镜像（背面丝印文字必须镜像，否则读出来是反的）。
    pub mirrored: bool,
    /// 水平对齐。
    pub h_align: HAlign,
    /// 垂直对齐。
    pub v_align: VAlign,
}

/// 水平对齐。锚点落在文字的哪一侧。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HAlign {
    /// 左对齐：锚点是文字左边缘。
    Left,
    /// 居中：锚点是文字中心。KiCad 的缺省。
    #[default]
    Center,
    /// 右对齐：锚点是文字右边缘。
    Right,
}

/// 垂直对齐。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VAlign {
    /// 顶对齐：锚点是文字顶部。
    Top,
    /// 居中。
    #[default]
    Center,
    /// 底对齐：锚点是文字基线。
    Bottom,
}

/// 一条丝印文字。
///
/// 板级文字（`gr_text`）用绝对坐标；封装内文字（`fp_text`）用相对封装原点的坐标。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Text {
    /// 稳定 id。
    pub id: EntityId,
    /// `fp_text` 的类型（`user` / `reference` / `value`）；板级文字为空。
    ///
    /// 保留原文而不是枚举：写回时原样写出去，往返才对得上。
    pub kind: String,
    /// 内容。
    pub text: String,
    /// 所在层。
    pub layer: LayerId,
    /// 位置。
    pub at: Point,
    /// 旋转。
    pub rotation: Angle,
    /// KiCad font size in file order (height, width).
    pub size: (Nm, Nm),
    /// 笔画粗细。
    pub thickness: Nm,
    /// 是否隐藏（`(hide yes)`）。
    pub hidden: bool,
    /// Permit upside-down footprint lettering. Board-level text always uses its given angle.
    #[serde(default)]
    pub unlocked: bool,
    /// 是否镜像（背面丝印）。
    pub mirrored: bool,
    /// 水平对齐。
    pub h_align: HAlign,
    /// 垂直对齐。
    pub v_align: VAlign,
}

/// 一个元件实例。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Footprint {
    /// 稳定 id。
    pub id: EntityId,
    /// 库标识，例如 `Resistor_SMD:R_0603_1608Metric`。
    pub library: String,
    /// 位号，例如 `R1`。
    pub reference: String,
    /// 值，例如 `10k`。
    pub value: String,
    /// 放置位置。
    pub at: Point,
    /// 旋转。
    pub rotation: Angle,
    /// 所在层。
    pub layer: LayerId,
    /// 文本字段，含位号与值的位置。
    pub properties: Vec<Property>,
    /// 封装内文字（`fp_text`），坐标相对封装原点。
    pub texts: Vec<Text>,
    /// 焊盘。
    pub pads: Vec<Pad>,
    /// 封装内图形：丝印、装配框、courtyard、fab 层。
    ///
    /// **坐标相对封装原点**，与 [`Pad::offset`] 同一坐标系。旋转与平移
    /// 尚未应用，原因同 [`Pad::offset`]。
    pub graphics: Vec<Graphic>,
}

/// 走线的几何形态。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrackKind {
    /// 直线段。
    Line {
        /// 起点。
        start: Point,
        /// 终点。
        end: Point,
    },
    /// 圆弧，三点定形。铜层上的弧与直线段是同一种电气连接。
    Arc {
        /// 起点。
        start: Point,
        /// 弧上中点。
        mid: Point,
        /// 终点。
        end: Point,
    },
}

/// 一段走线。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    /// 稳定 id。
    pub id: EntityId,
    /// 所属网络。
    pub net: Option<EntityId>,
    /// 所在层。
    pub layer: LayerId,
    /// 线宽。
    pub width: Nm,
    /// 几何。
    pub kind: TrackKind,
}

impl Track {
    /// 起点。
    #[must_use]
    pub fn start(&self) -> Point {
        match self.kind {
            TrackKind::Line { start, .. } | TrackKind::Arc { start, .. } => start,
        }
    }

    /// 终点。
    #[must_use]
    pub fn end(&self) -> Point {
        match self.kind {
            TrackKind::Line { end, .. } | TrackKind::Arc { end, .. } => end,
        }
    }

    /// 是否为圆弧。
    #[must_use]
    pub fn is_arc(&self) -> bool {
        matches!(self.kind, TrackKind::Arc { .. })
    }
}

/// 一个过孔。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Via {
    /// 稳定 id。
    pub id: EntityId,
    /// 所属网络。
    pub net: Option<EntityId>,
    /// 位置。
    pub at: Point,
    /// 钻孔直径。
    pub drill: Nm,
    /// 焊环外径。
    pub diameter: Nm,
    /// 起始层。
    pub from: LayerId,
    /// 结束层。
    pub to: LayerId,
}

/// 图形元素的几何形态。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GraphicKind {
    /// 直线。
    Line {
        /// 起点。
        start: Point,
        /// 终点。
        end: Point,
    },
    /// 轴对齐矩形。
    Rect {
        /// 一个角。
        start: Point,
        /// 对角。
        end: Point,
    },
    /// 圆。`end` 是圆周上一点，半径由它决定 —— 这是 KiCad 的表示方式。
    Circle {
        /// 圆心。
        center: Point,
        /// 圆周上一点。
        end: Point,
    },
    /// 圆弧，三点定形。
    Arc {
        /// 起点。
        start: Point,
        /// 弧上中点。
        mid: Point,
        /// 终点。
        end: Point,
    },
    /// 折线 / 多边形轮廓。
    Poly {
        /// 顶点。
        points: Vec<Point>,
    },
}

/// 一个非电气图形（板框、装配框、丝印线条等）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Graphic {
    /// 稳定 id。
    pub id: EntityId,
    /// 所在层。
    pub layer: LayerId,
    /// 线宽。
    pub width: Nm,
    /// 是否填充闭合图形。
    #[serde(default)]
    pub filled: bool,
    /// 几何。
    pub kind: GraphicKind,
}

/// 一块覆铜区。
///
/// 只存**轮廓**。填充结果是派生数据（FORMAT.md F5），重算即可，
/// 存进来只会让文件自相矛盾。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Zone {
    /// 稳定 id。
    pub id: EntityId,
    /// 所属网络。
    pub net: Option<EntityId>,
    /// 覆盖的层。
    pub layers: Vec<LayerId>,
    /// 优先级，数值大的先填。
    pub priority: i32,
    /// 与不同网络铜皮的间距。
    pub connect_clearance: Option<Nm>,
    /// 最小铺铜厚度。
    pub min_thickness: Option<Nm>,
    /// 热焊盘间隙。
    pub thermal_gap: Option<Nm>,
    /// 热焊盘辐条宽度。
    pub thermal_bridge_width: Option<Nm>,
    /// 外轮廓顶点。
    pub outline: Vec<Point>,
}

/// A layer-specific copper island cached by the source file. Kept outside the
/// editable document so geometry changes cannot silently persist a stale pour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZoneFill {
    /// Rule outline this island belongs to.
    pub zone: EntityId,
    /// Copper layer of this island.
    pub layer: LayerId,
    /// Boundary in board coordinates. KiCad links holes with doubled edges.
    pub points: Vec<Point>,
}

/// 设计数据本身。
///
/// 只放**可序列化的内容**。编辑状态（事务、undo、视口）属于 `pcb-core` 与
/// `pcb-session`，不在这里。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Document {
    /// 板名。
    pub name: String,
    /// 叠层。
    pub layers: Vec<Layer>,
    /// 网表。
    pub nets: Vec<Net>,
    /// 元件。
    pub footprints: Vec<Footprint>,
    /// 走线。
    pub tracks: Vec<Track>,
    /// 过孔。
    pub vias: Vec<Via>,
    /// 覆铜区。
    pub zones: Vec<Zone>,
    /// 板级文字（`gr_text`），绝对坐标。
    pub texts: Vec<Text>,
    /// 非电气图形。
    pub graphics: Vec<Graphic>,
}

impl Document {
    /// 按名字查网络。
    #[must_use]
    pub fn net_by_name(&self, name: &str) -> Option<&Net> {
        self.nets.iter().find(|n| n.name == name)
    }

    /// 按 id 查网络名。
    #[must_use]
    pub fn net_name(&self, id: EntityId) -> Option<&str> {
        self.nets
            .iter()
            .find(|n| n.id == id)
            .map(|n| n.name.as_str())
    }

    /// 按名字查层。
    #[must_use]
    pub fn layer_by_name(&self, name: &str) -> Option<&Layer> {
        self.layers.iter().find(|l| l.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nm_is_ordered() {
        assert!(Nm(-1) < Nm::ZERO);
        assert!(Nm::ZERO < Nm(1));
    }

    #[test]
    fn nm_arithmetic() {
        assert_eq!(Nm(300) + Nm(400), Nm(700));
        assert_eq!(Nm(300) - Nm(400), Nm(-100));
    }

    #[test]
    fn angle_common_values_are_exact() {
        assert_eq!(Angle::from_deg(90).millideg(), 90_000);
        assert_eq!(Angle::from_deg(180).millideg(), 180_000);
        assert_eq!(Angle::from_deg(270).millideg(), 270_000);
    }

    #[test]
    fn rect_from_points_normalizes() {
        let r = Rect::from_points(Point::new(100, 200), Point::new(0, 0));
        assert_eq!(r.min, Point::new(0, 0));
        assert_eq!(r.max, Point::new(100, 200));
        assert_eq!(r.size(), (Nm(100), Nm(200)));
    }

    #[test]
    fn entity_ids_are_unique() {
        let a = EntityId::new();
        let b = EntityId::new();
        assert_ne!(a, b);
    }

    #[test]
    fn net_lookup_by_name() {
        let doc = Document {
            nets: vec![Net {
                id: EntityId::new(),
                name: "GND".into(),
            }],
            ..Document::default()
        };
        assert_eq!(doc.net_by_name("GND").map(|n| n.id), Some(doc.nets[0].id));
        assert!(doc.net_by_name("VCC").is_none());
    }
}
