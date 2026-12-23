import { t } from './i18n';

// Preserve the native report verbatim for exports. Translate recognized
// solver messages only when displaying them, retaining any unknown details.
const notes: Record<string, string> = {
  '未找到可用的成对通道。请调整端点或周边铜线后重试。':
    'No paired route found. Adjust the endpoints or nearby copper and try again.',
  '缺少与发送焊盘绑定的器件、出处、测试条件和两组负载电压电流数据，驱动按估算处理':
    'The driver is estimated. The source pad needs a device, reference, test conditions and two voltage/current samples.',
  '工况沿用默认限值，需确认接收端预算': 'This case uses default limits. Check the receiver budget.',
  '多端网络未启用支路模型，当前只求解主路径':
    'Branch modelling is off for this multi-drop net. Only the main path was solved.',
  差分传播时差超出工况限值: 'Differential skew exceeds the case limit.',
  '标称过冲超限，需核对实际驱动、端接和参考面':
    'Nominal overshoot exceeds the limit. Check the actual driver, termination and reference.',
  有驱动依据的工况过冲超出限值: 'Overshoot exceeds the limit with the specified driver.',
  过冲硬约束缺少可信驱动或路径证据:
    'The hard overshoot check lacks verified driver or path evidence.',
  有驱动依据的过冲超出明确指定的硬限值:
    'Overshoot with the verified driver exceeds the specified hard limit.',
  '有驱动依据的过冲超出筛查限值，建议优化端接或走线':
    'Overshoot with the verified driver exceeds the screening limit. Consider changing the termination or routing.',
  '有依据的过冲超出筛查限值，可试算改进方案':
    'Verified overshoot exceeds the screening limit. Try an alternative design.',
  'SI 工况需要复核驱动、接收端或实际回流':
    'Check the driver, receiver or return path for these SI cases.',
  '候选降低了已有 SI 工况的可信度': 'The candidate weakens the evidence for an existing SI case.',
  减少有驱动依据的过冲超限工况: 'Fewer overshoot violations with verified drivers',
  'receiver_model 仅支持单端 SI 工况': 'receiver_model supports only single-ended SI cases.',
  'receiver_model 必须为对象': 'receiver_model must be an object.',
  '接收模型需匹配 to_pad，并提供器件、门限及采样条件的依据':
    'Match to_pad and provide the device and the source of the input thresholds and sampling conditions.',
  '接收门限需要 0 ≤ vil_v < vih_v ≤ 1000 V':
    'Input thresholds must satisfy 0 ≤ vil_v < vih_v ≤ 1000 V.',
  'receiver_model.role 需要 clock 或 data': 'Set receiver_model.role to clock or data.',
  采样保持时窗溢出: 'The sampling window exceeds the numeric range.',
  接收筛查缺少完整波形或唯一的输入半幅上升沿:
    'Input screening needs a complete waveform with one rising input crossing at 50%.',
  建立或保持时间超出接收波形覆盖范围:
    'The receiver waveform does not cover the entire setup and hold window.',
  预期高电平的建立保持时窗内出现确定低电平:
    'A definite low occurred in the setup and hold window for an expected high.',
  建立保持时窗内电压进入接收端未定义区间:
    'The receiver voltage entered the undefined range during setup or hold.',
  未捕获确定的时钟初始低电平: 'The initial clock level was not a definite low.',
  '单次上升激励后时钟再次进入确定低电平，存在额外边沿':
    'The clock returned to a definite low after a single rising step, creating an extra edge.',
  时钟在仿真时窗内始终为确定低电平: 'The clock stayed low throughout the simulated interval.',
  时钟在仿真时窗内未达到确定高电平:
    'The clock never reached a definite high in the simulated interval.',
  '时钟在未定义电平区间内回摆，需复核实际翻转门限':
    'The clock reversed direction in the undefined range. Check the actual switching threshold.',
  '驱动或路径证据不足，接收端筛查仅供参考':
    'Driver or path evidence is incomplete. Receiver screening is advisory.',
  '仅筛查单次上升阶跃，时间相对输入半幅上升沿，采样点之间按线性插值。未计算完整位流、接收器内部滤波和抖动。':
    'One rising step, timed from 50% of the rising input with linear interpolation between samples. This check excludes full bit streams, receiver filtering and jitter.',
  指定地网络缺失或与信号网络重合: 'The ground net is missing or is also the signal net.',
  'SI 工况含估算或参考面不确定性，请复核驱动、负载和实际回流':
    'SI cases contain estimates or uncertain references. Review drivers, loads and return paths.',
  多路电源联合规划: 'Joint supply planning',
  减少供电线段和铜区边界复杂度: 'Simplified supply traces and zone outlines',
  供电规划缺少有效板框: 'Power planning requires a valid board outline',
  '没有可用的供电候选，请检查允许层、可编辑主干、已有铜区和可达端点':
    'No supply options. Check allowed layers, editable trunks, existing pours and reachable endpoints.',
  优化布局与布线: 'Optimize placement and routing',
  整板布局与布线优化: 'Board placement and routing',
  多端功能区重构: 'Regroup multi-drop components',
  多端分支与主干重构: 'Rebuild branches and trunk',
  多端差分主干: 'Multi-drop pair trunk',
  功能区重排: 'Rearrange region',
  多端差分重构: 'Rebuild multi-drop pair',
  分支与主干重构: 'Rebuild branches and trunk',
  仿真偏斜补偿: 'Simulated skew correction',
  '存在 DRC 错误': 'DRC errors detected',
  连通性不完整: 'Incomplete connectivity',
  差分几何检查不完整: 'Incomplete differential geometry checks',
  回流路径或分支长度仍需单独复核: 'Review return paths or branch lengths separately',
  布局观感低于设定目标: 'Appearance score below target',
  缺少可评价的布局样本: 'No layout samples to score',
  '自动差分预检仅供参考，需确认端点、负载与限值':
    'Automatic checks are advisory. Verify endpoints, loads and limits.',
  '尚未配置仿真工况，仅能比较几何方案': 'No explicit cases. Only geometry can be compared.',
  '已配置工况均满足余量目标，布局观感达标':
    'Configured cases meet margin targets and the appearance target is met.',
  仿真超出工况硬限值: 'A simulation exceeded a hard limit',
  '仿真未超限，仍缺少指定的设计余量': 'Within limits but short of the requested margin',
  '缺少有效仿真证据，请复核工况': 'Inconclusive simulation. Check the case inputs.',
  走线规整: 'Routing regularity',
  丝印可读性: 'Silkscreen legibility',
  同类器件对齐: 'Similar part alignment',
  行列等距: 'Even spacing',
  朝向一致: 'Consistent orientation',
  板边接口居中与对称: 'Edge connector centering and symmetry',
  视觉平衡: 'Visual balance',
  功能聚集: 'Functional grouping',
  '直线方向和连续走线的转角负担，忽略共线分段和分支接点':
    'Trace directions and bends, excluding collinear splits and branch points',
  '同面文字笔画包围框与其他文字、封装本体及焊盘的避让比例':
    'Fraction of text stroke bounds clear of other text, bodies and pads on the same side',
  '同面同封装近邻的横向或纵向偏移，相对本体尺寸计算':
    'Offset between neighboring packages of the same type and side, relative to body size',
  '同类器件成行时，相邻两段节距之差占平均节距的比例':
    'Difference in adjacent pitches relative to mean pitch for rows of similar parts',
  '同类近邻旋转方向的一致性，电阻、电感和磁珠按轴向比较':
    'Orientation of similar nearby parts. Resistors, inductors and beads use axial alignment.',
  '近矩形板的边缘接口，相对边中点或同类接口镜像的位置偏差':
    'Edge connector offset from the edge midpoint or a matching mirrored connector on nearly rectangular boards',
  '器件较多时，按封装面积平方根加权的同面重心偏离板心程度':
    'Offset from board center, weighted by square root of package area for parts on the same side',
  '连接少量器件的信号网，按板框对角线归一化相连焊盘的间距':
    'Pad spacing on low fan-out signals relative to the board diagonal',
  长度差超限: 'Length mismatch exceeds the limit.',
  时延差超限: 'Delay spread exceeds the limit.',
  去耦端点不能是非金属化孔或未连接焊盘: 'Bypass endpoints must be connected pads or plated holes.',
  参考面无效: 'Invalid reference plane.',
  去耦焊盘层无效: 'Invalid bypass pad layer.',
  '电源脚和回流脚须属于同一器件，网络须匹配':
    'Power and return pins must belong to the same part and use matching nets.',
  无法确定标称电容值: 'Nominal capacitance is unknown.',
  需要独立的两端电容: 'A separate two-terminal capacitor is required.',
  电容供电网络不匹配: 'The capacitor supply net does not match.',
  电容回流网络不匹配: 'The capacitor return net does not match.',
  容量或铜路长度超限: 'Capacitance or copper path length is outside the limits.',
  缺少可验证的覆铜证据: 'No verifiable copper pour evidence',
  '缺少封闭板框，无法计算覆铜率': 'A closed board outline is required to measure copper coverage.',
  悬浮铜岛数量超过上限: 'Too many floating copper islands.',
  缺少连接两个地铜层的有效缝合过孔: 'No effective stitching via joins two ground pours.',
  '缺少指定 reference_net 的差分对，无法验证参考连续性':
    'No differential pair has a reference_net. Reference continuity is unverified.',
  请先修复覆铜设置并重新建立任务: 'Correct the copper pours and start a new task.',
  回流: 'Return',
  信号换层附近未找到跨越两个参考层的参考网络过孔:
    'No return via spans both reference planes near this layer transition.',
  '叠层铜厚之和必须小于板厚，且相邻铜层不能重叠，请核对铜厚与层间距':
    'Copper layers must fit inside the board without overlap. Check copper thickness and spacing.',
  '无钻孔的多层焊盘无法确定端口所在层，请按铜层拆分焊盘':
    'Split a multi-layer pad without a drill into individual layer pads to identify the port.',
  非金属化孔不能作为地回流端点: 'A non-plated hole cannot serve as a ground terminal.',
  去耦布局: 'Bypass layout',
  激励端由程序推断: 'Inferred signal driver',
  信号或近场路径需复核: 'Check signal or near-field paths',
  存在同层近平行走线: 'Nearby parallel traces on this layer',
  直流求解未完成: 'DC analysis incomplete',
  负载预算未完整录入: 'Load budget incomplete',
  电源端由程序推断: 'Inferred power source',
  有载流段未达到工况要求的线宽: 'Some traces are too narrow for this load',
  按同一器件最近地脚估算: 'Estimated from the nearest ground pin on the same part',
  去耦路径过长或不可解: 'Bypass path too long or unresolved',
  存在未建模电容: 'Some capacitors are unmodeled',
  '仅检查专用电容的供电侧铜路径，缺少片内稳压器电气模型':
    'Checked the supply-side copper path only. No electrical model for the on-chip regulator.',
  专用电容路径超限或不可解: 'Dedicated bypass path too long or unresolved',
  '按网络统计至少有一个端点或电源模型算出结果的网络。通过仅指已运行的筛查项，未包含器件全功能和法规认证。':
    'Coverage counts nets with at least one endpoint or power result. Passing applies only to checks performed. Full device functionality and regulatory certification are outside the scope.',
  '自动选择激励端，需核实驱动方向与负载':
    'Driver selected automatically. Verify direction and loads.',
  '多端网络逐端施加负载，其余焊盘按支路电容建模，请核对各端器件':
    'Multi-drop net. Each receiver is loaded in turn. Verify the branch capacitances used for the other pads.',
  '收发焊盘无效或不足两个，需指定不同的同网端点': 'Choose two distinct endpoints on the same net.',
  '单网铜图元过多，请分段计算': 'Too many copper objects on one net. Analyze smaller sections.',
  '达到计算上限，剩余端点待复核': 'Solver limit reached. Review remaining endpoints.',
  '过冲或偏斜超限，复核端接、等长和分支长度':
    'Excessive overshoot or skew. Check termination, length matching and branches.',
  '回路近场超限，复核回流面积和信号电流':
    'Excessive near field. Check loop area and signal current.',
  '未指定的支路负载没有计入电流，请复核 unknown_pads 并在 rail_loads 补上预算，包括外设和额外电源脚。':
    'Unspecified loads are excluded from the current. Check unknown_pads and add peripheral and extra pin currents in rail_loads.',
  绕行层必须是另一有效铜层: 'Choose a different copper layer for the detour.',
  换层绕障需要封闭板框: 'A layer detour requires a closed outline.',
  '绕行层未启用信号布线，请复核叠层与网络规则':
    'Check the stackup and net rules. The detour layer does not allow automatic signal routing.',
  每个差分网络需要两个可用的通孔名额: 'Each differential net must allow two more through vias.',
  阻抗反算下的绕行层仅支持外层微带:
    'With an impedance target, the detour must use an outer microstrip layer.',
  无法估算绕行层阻抗: 'Could not estimate impedance on the detour layer.',
  绕行层在相同线宽下超出差分阻抗容差:
    'The same trace width exceeds the impedance tolerance on the detour layer.',
  '换层过孔外径、钻孔或环宽不满足规则':
    'Check the via diameter, drill and annular ring against the rules.',
  端部没有足够的成对换层空间: 'Insufficient room for a matched pair of transitions.',
  '每网换层上限只能是 2、4、6 或 8 次': 'Choose 2, 4, 6 or 8 transitions per net.',
  设置换层上限时必须指定绕行层: 'Select a detour layer for the transition limit.',
  '当前电路模型仅支持直线分段，请先离散化曲线':
    'Convert curves into straight segments before measuring.',
  该路径没有可建模的直线走线: 'No straight trace segments on this path.',
  '路径过于复杂，请按焊盘分段仿真': 'Path too complex. Split the analysis at pads.',
  '支路超过 4096 段，请分网分析': 'More than 4096 branch segments. Analyze the nets separately.',
  '单网模型超过 4096 个铜图元，请分段分析':
    'More than 4096 copper primitives. Analyze smaller sections.',
  此求解器不支持自定义多轮廓焊盘或非金属化导电孔:
    'Custom multi-contour pads and conductive non-plated holes are unsupported.',
  '仿真需要原生 PCB 文档': 'Use a native board for simulation.',
  差分两线必须使用不同网络: 'Select two different nets.',
  请选择两个不同的端点焊盘: 'Select two different endpoint pads.',
  '差分网络存在铜箔接触或几何无效，请先检查短路': 'Check the pair for shorts or invalid geometry.',
  '信号网有闭环或并联铜路，支路反射模型只支持树状拓扑':
    'Multiple paths found. Check for loops or parallel copper paths.',
  '没有可用的成对换层路径，已保留原板。': 'No valid via pair. The board is unchanged.',
  '蛇形位置须为 0 至 100 之间的整数': 'Meander position must be an integer from 0 to 100.',
  '伸展方向须为 1 或 -1': 'Direction must be either 1 or -1.',
  蛇形线超出坐标范围: 'The meander exceeds the coordinate range.',
  '蛇形折返侵入同网铜箔，请调整蛇形位置或方向':
    'The meander overlaps same-net copper. Adjust its position or direction.',
  目标线段长度必须大于原长: 'Target length must exceed the current length.',
  '蛇形线节距不足，请增加节距': 'Increase the meander pitch.',
  当前节距和幅度下没有足够的调长空间: 'Insufficient tuning space for this pitch and amplitude.',
  等长调节需要水平或垂直直线: 'Tuning requires a horizontal or vertical trace.',
  目标目录已存在: 'The destination directory already exists.',
  交付需要匹配板图修订: 'The board revision must match the preflight.',
  '交付内容或策略已变化，请重新预检': 'The contents or policy have changed. Run preflight again.',
  '预检未通过，交付已阻止': 'Preflight failed. Release blocked.',
  '试算工况或文档已更改，请重新预览': 'The case or document changed. Preview again.',
};
const templates: [RegExp, string][] = [
  [
    /^receiver_model\.(.+) 须为非负有限数$/,
    'receiver_model.$1 must be a finite nonnegative number.',
  ],
  [/^接收模型不支持字段 (.+)$/, 'Unsupported receiver field $1.'],
  [/^未声明 (.+)，使用求解器默认值$/, 'Solver defaults used for $1'],
  [
    /^(.+) 为内层，单参考面近似未考虑双侧耦合$/,
    '$1 is internal. The single-plane model omits two-sided coupling.',
  ],
  [
    /^(.+) 缺少已填充的指定地参考面，标称参考为假定值$/,
    '$1 has no filled ground reference. The nominal plane is assumed.',
  ],
  [
    /^(.+) 的指定地参考铜未完全覆盖走线投影，未建模缺口绕行$/,
    'Ground does not cover the entire $1 trace. Detours around gaps are not modelled.',
  ],
  [/^(.+) 的 (.+) 覆铜存在无法解析的边界$/, 'Cannot read the $2 pour boundary on $1.'],
  [
    /^改变参考面假设后过冲限值判定发生变化$/,
    'Changing the reference changes the overshoot result against its limit.',
  ],
  [
    /^改变参考面假设后偏斜限值判定发生变化$/,
    'Changing the reference changes the skew result against its limit.',
  ],
  [/^理想交流参考面对照未能求解：(.+)$/, 'The ideal AC reference could not be solved. $1'],
  [
    /^设计负载的稳态电流 (.+) mA 超出取样区间 (.+) 至 (.+) mA，结果依赖外推$/,
    'The steady current of $1 mA is outside the sampled range of $2–$3 mA. The model extrapolates.',
  ],
  [/^(.+) · 收缩补强区 (\d+)$/, '$1 · Shrink reinforcement $2'],
  [/^(.+) · 扩展补强区 (\d+)$/, '$1 · Expand reinforcement $2'],
  [/^(.+) · 局部覆铜 (\d+)$/, '$1 · Local pour $2'],
  [/^(.+) · 混合供电 (\d+)$/, '$1 · Hybrid supply $2'],
  [/^(.+) · 加宽主干 (\d+)$/, '$1 · Widen trunk $2'],
  [/^(.+) · 专用电源面 (\d+)$/, '$1 · Dedicated power plane $2'],
  [/^(.+) · 主干单侧补强 (\d+)$/, '$1 · Single-sided trunk reinforcement $2'],
  [/^(.+) 地铜分裂或整层失去连接$/, '$1 · Ground copper split or became disconnected'],
  [/^(.+) 缺少原地铜$/, '$1 · Missing original ground copper'],
  [/^(.+) 专用地层覆盖下降$/, '$1 · Less copper on a dedicated ground layer'],
  [/^(.+) 新增参考铜缺口$/, '$1 · New reference gap'],
  [/^(.+) 过孔数 (\d+) 低于设定下限$/, '$1 · Via count $2 is below the minimum'],
  [
    /^(.+) 峰值电流密度超出 (.+) A\/mm² 或无法核实$/,
    '$1 · Peak density exceeds $2 A/mm² or is unknown',
  ],
  [
    /^(.+) 铜区在 (.+) mm 尺度分裂或消失，需复核铜颈$/,
    '$1 · Copper splits or disappears at $2 mm. Review the neck.',
  ],
  [/^缺少 (.+)$/, 'Missing $1'],
  [/^(.+) 不唯一$/, '$1 is ambiguous.'],
  [/^(.+) 无连续可测铜路$/, '$1 has no measurable continuous copper path.'],
  [
    /^(.+) 缺少可验证的直连或连续平面路径$/,
    '$1 has no verified direct connection or continuous plane path.',
  ],
  [
    /^(.+) 需要两个唯一具名焊盘，多端网请声明 endpoints$/,
    '$1 requires two uniquely named pads. Specify endpoints for multi-drop nets.',
  ],
  [/^(.+) 超出走廊或铜层限制$/, '$1 goes outside the allowed corridor or layer.'],
  [/^(.+) 拐点或层序与组内首线不同$/, '$1 differs from the first trace in bends or layer order.'],
  [/^(.+) 换层过孔数量、层对或轴线不一致$/, '$1 has a different via count, layer pair or axis.'],
  [/^网络 (.+) 未找到唯一焊盘 (.+)$/, 'Net $1 has no unique pad named $2.'],
  [
    /^网络 (.+) 从 (.+) 到 (.+) 没有连续铜路径$/,
    'Net $1 has no continuous copper path from $2 to $3.',
  ],
  [/^(.+ · .+) 缺少覆铜区$/, '$1 · Missing pour zone'],
  [/^(.+ · .+) 存在空铜区$/, '$1 · Empty pour zone'],
  [/^(.+ · .+) 覆铜率低于目标$/, '$1 · Below minimum copper coverage'],
  [/^(.+ · .+) 未启用孤岛移除$/, '$1 · Island removal is off'],
  [/^(.+ · .+) 覆铜缓存已过期，请重铺$/, '$1 · Refill the stale copper pour'],
  [
    /^(.+) 缺少 reference_net，无法验证参考连续性$/,
    '$1 · Missing reference_net. Reference continuity is unverified.',
  ],
  [
    /^(.+) 参考平面不连续或缺少有效回流证据$/,
    '$1 · Reference plane interrupted or return path unverified',
  ],
  [/^仿真偏斜补偿 · (.+)$/, 'Simulated skew correction · $1'],
  [/^差分主干重布 · (.+)$/, 'Reroute pair trunk · $1'],
  [/^功能区 (\d+) 重排 · (\d+) 件 · (\d+)$/, 'Rearrange region $1 · $2 parts · $3'],
  [/^多端差分 · 成对扇出 · (\d+)$/, 'Multi-drop pair · Paired breakout · $1'],
  [/^多端差分 · 错位换层 · (\d+)$/, 'Multi-drop pair · Staggered transitions · $1'],
  [/^多端差分 · 跨层短接 · (\d+)$/, 'Multi-drop pair · Layer bridge · $1'],
  [/^多端差分 · 无过孔树 · (\d+)$/, 'Multi-drop pair · Via-free tree · $1'],
  [/^参考铜投影缺失 ([\d.]+) mm$/, 'Reference gap $1 mm'],
  [
    /^(.+) 所在器件缺少 (.+) 回流焊盘，请显式设置回流端点$/,
    'No $2 pad on the part at $1. Specify return endpoints.',
  ],
  [/^(.+) 不在回流网络 (.+) 上$/, '$1 is outside return net $2.'],
  [
    /^(.+) 的回流在当前网格不可分辨或不连通$/,
    'Return for $1 is unresolved or disconnected at this grid size.',
  ],
  [
    /^换层回流按最近参考过孔估算，最远 ([\d.]+) mm，请复核铺铜连续性及缝合位置$/,
    'Estimated using nearest reference vias up to $1 mm away. Verify pours and stitching.',
  ],
  [
    /^跨层回路缺少 (.+) 邻近的 (.+) 覆铜，不能估算回流$/,
    'The layer transition lacks a filled $2 reference near $1. Return path unresolved.',
  ],
  [
    /^(.+) · (.+) 邻近层缺少已填充的 (.+) 参考铜区，请复查回流$/,
    '$1 · $2 lacks a filled $3 reference plane. Check return continuity.',
  ],
  [
    /^(.+) · (.+) 有 ([\d.]+) mm 中心线投影未被(?:对面|所选参考层的) (.+) 铜区覆盖，请复查回流$/,
    '$1 · $2 has $3 mm outside the selected $4 plane. Check return continuity.',
  ],
  [
    /^网络 (.+) 包含覆铜，中心线模型不能求解平面电流$/,
    'Net $1 includes a pour. The centerline model cannot resolve plane current.',
  ],
  [
    /^网络 (.+) 的支路或焊盘与主路径不连通.*$/,
    'Path incomplete on $1. Check the pads and branches.',
  ],
  [/^网络 (.+) 未找到唯一焊盘 (.+)$/, 'Pad $2 is missing or ambiguous on $1.'],
  [
    /^(.+) 包含分支、断点或复杂走线，铜长差 ([\d.]+) mm 仅供参考，需按端点复核$/,
    '$1 has branches, breaks or complex routing. Verify estimated skew of $2 mm by endpoint.',
  ],
];
export function simulationText(message?: string) {
  if (!message || document.documentElement.lang !== 'en') return message;
  if (notes[message]) return t(message, notes[message]);
  for (const [pattern, translation] of templates)
    if (pattern.test(message)) return message.replace(pattern, translation);
  return t(message);
}
