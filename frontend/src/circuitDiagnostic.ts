// Keep the solver's raw report intact. Match complete diagnostic templates,
// never translated substrings in user-provided references, net names or paths.
import { t } from './i18n';

const messages = new Map<string, string>([
  ['噪声分析仅支持一个非接地电压探针', 'Noise requires one voltage probe other than ground.'],
  ['噪声分析暂不支持参数研究', 'Parameter studies are unavailable for noise analysis.'],
  [
    '噪声分析的起始频率和点数须为正，终止频率不得低于起始频率，最多 100000 点',
    'Use positive frequencies and points per decade. Stop at or above the start frequency. Limit 100,000 points.',
  ],
  [
    '噪声分析需要 CircuitCraft 0.6.0 或更高版本',
    'Noise analysis requires CircuitCraft 0.6.0 or later.',
  ],
  ['器件未建模', 'No circuit model'],
  ['原理图电气检查未通过', 'The schematic failed its electrical checks.'],
  ['缺少器件编号', 'Missing part ID.'],
  ['原理图没有器件', 'The schematic has no components.'],
  ['位号与器件清单不一致', 'The references do not match the parts list.'],
  ['电路范围包含重复位号', 'The circuit contains duplicate references.'],
  ['找不到器件', 'Component not found'],
  ['网络名称重复，请显式命名', 'Duplicate net name. Assign a unique name'],
  ['引脚编号重复', 'Duplicate pin number'],
  ['激励或参考地未接入所选器件', 'Drive or ground is outside the selected circuit'],
  ['激励和参考地相同或被 0 Ω 跳线短接', 'Drive and ground coincide or are shorted by a 0 Ω link.'],
  [
    '激励到参考地没有完整支路，请核对所选器件',
    'No complete path from drive to ground. Check the selected parts.',
  ],
  ['辅助供电未接入所选器件', 'The DC supply is outside the selected circuit.'],
  ['辅助供电不可与激励或地重合、短接', 'The DC supply must be separate from drive and ground.'],
  ['电压探针不在电路范围内', 'Voltage probe outside the circuit'],
  ['电流探针不在电路范围内或为理想跳线', 'Current probe outside the circuit or on an ideal jumper'],
  ['电路仿真参数无效', 'Invalid simulation settings'],
  ['至少选择一个电压或电流探针', 'Select a voltage or current probe.'],
  [
    '原理图、器件库、工况或探针已更改，请重新检查电路',
    'Schematic, library, setup or probes changed. Check the circuit again.',
  ],
  ['参数研究包含重复位号', 'Duplicate study reference'],
  ['请先设置参数研究使用的探针', 'Select a study probe first.'],
  ['仅支持所选电路内的非零 R、L、C', 'Select a nonzero R, L or C in this circuit'],
  ['容差必须大于 0% 且小于 100%', 'Tolerance must be above 0% and below 100%'],
  ['合格下限不能高于上限', 'The lower limit cannot exceed the upper limit.'],
  [
    '直流扫描步进无效、方向错误或超过 100000 个采样点',
    'Check the DC step, sweep direction and 100,000 sample limit.',
  ],
  [
    '交流幅值、起始频率和点数须为正，终止频率不得低于起始频率，最多 100000 点',
    'Use positive amplitude, frequency and point count. Stop at or above the start frequency. Limit 100,000 points.',
  ],
  [
    '瞬态输出间隔和终止时间须为正，上升时间须在 0 到终止时间内，最多 100000 点',
    'Use a positive interval and stop time. Rise time must be within the run. Limit 100,000 points.',
  ],
  [
    '参数扫描限 1 个器件、2 至 1001 个点，不接受 samples 和 seed',
    'Use one part and 2–1,001 points. Omit samples and seed.',
  ],
  [
    '容差角点限 1 至 8 个器件，不接受 points、samples 和 seed',
    'Use 1–8 parts for corners. Omit points, samples and seed.',
  ],
  [
    '蒙特卡洛限 1 至 32 个器件、2 至 4096 个样本和一个无符号 32 位种子，不接受 points',
    'Use 1–32 parts, 2–4,096 samples and an unsigned 32-bit seed. Omit points.',
  ],
  [
    '未找到 CircuitCraft，请设置 CIRCUITCRAFT_BIN 为本机可执行文件的绝对路径',
    'CircuitCraft was not found.',
  ],
  [
    'CIRCUITCRAFT_BIN 必须是 CircuitCraft 可执行文件的绝对路径',
    'CIRCUITCRAFT_BIN must be the absolute path to CircuitCraft.',
  ],
  ['无法运行 CircuitCraft', 'Cannot start CircuitCraft'],
  ['未返回错误详情', 'No error details returned'],
  ['CircuitCraft 报告 JSON 无效', 'Invalid CircuitCraft report JSON'],
  [
    'CircuitCraft 报告与本次仿真不符或样本无效',
    'The CircuitCraft report does not match this run or contains invalid samples.',
  ],
  ['CircuitCraft 网表超过 2 MiB 限制', 'CircuitCraft netlist exceeds 2 MiB.'],
  [
    'CircuitCraft 输出超过大小限制，请减少采样点或元件数',
    'CircuitCraft output is too large. Use fewer samples or parts.',
  ],
  ['CircuitCraft 求解超时，请缩小仿真范围', 'CircuitCraft timed out. Narrow the simulation scope.'],
  ['模型文件超过 2 MiB', 'Model file exceeds 2 MiB'],
  ['所选器件模型合计超过 2 MiB', 'Selected models total more than 2 MiB.'],
  ['模型缺少复核依据或器件编号无效', 'Missing model review evidence or invalid part ID.'],
  [
    '模型库索引包含重复记录或无效摘要',
    'The library index contains duplicate entries or invalid digests.',
  ],
  [
    '模型库索引与当前自有器件库发布版本或 SHA-256 不一致',
    'Model index and library release or SHA-256 do not match.',
  ],
  ['模型库拒绝链接或非文件路径', 'Model libraries require regular files without symlinks'],
  [
    'PCBCRAFT_SPICE_LIBRARY 须为本机绝对路径',
    'PCBCRAFT_SPICE_LIBRARY must be an absolute local path.',
  ],
  ['SPICE 子电路入口重名', 'Duplicate SPICE subcircuit name'],
  ['SPICE 文件不是 UTF-8', 'SPICE file is not UTF-8.'],
  [
    'SPICE 文件须为独立 .subckt，入口、引脚顺序与模型声明一致',
    'Provide a standalone .subckt with the declared entry and pin order.',
  ],
  [
    '不允许在器件模型中加入指令、外部激励或其他子电路',
    'Remove directives, external sources and nested subcircuits from the model',
  ],
  ['无法确认自有器件库', 'Cannot verify the component library.'],
  ['无法解析模型库索引', 'Cannot parse the model index'],
  ['无法打开本机模型库', 'Cannot open the local model library'],
  ['器件库发布信息无效', 'Invalid library release metadata'],
  [
    'SPICE 模型须先预检端口和来源后传入 expected_fingerprint',
    'Review SPICE ports and sources before passing expected_fingerprint.',
  ],
  [
    '局部试算需先检查电路，确认省略的负载按开路处理后传入 expected_fingerprint',
    'Check the circuit and confirm open boundaries before passing expected_fingerprint.',
  ],
  [
    '参数研究须先确认器件、探针与运行次数后传入 expected_fingerprint',
    'Confirm the study parts, probes and run count before passing expected_fingerprint.',
  ],
]);

const templates: [RegExp, string][] = [
  [
    /^网络 (.+) 浮空或缺少直流回路，请检查参考地与支路$/,
    'Net $1 is floating or has no DC return path.',
  ],
  [/^(.+) 的两端被短接$/, 'Both terminals of $1 are shorted.'],
  [
    /^(.+) 在直流工作点形成理想电感或电源回路$/,
    '$1 forms a loop of ideal inductors or sources at DC.',
  ],
  [/^(.+) 标记为不装配，请从支路中排除$/, '$1 is marked DNP. Exclude it from the branch.'],
  [
    /^(.+) 未绑定当前自有库或实例已更改，请先核对器件来源$/,
    '$1 is unbound or modified. Verify its library source.',
  ],
  [
    /^(.+) 缺少已复核的电路模型（(.*)），请核对自有库或明确选择 R\/L\/C 支路$/,
    '$1 has no reviewed circuit model ($2).',
  ],
  [/^(.+) 缺少网络连接$/, '$1 has no net connection.'],
  [/^(.+) 的 SPICE 模型引脚重复或未连接$/, '$1 has a duplicate or disconnected SPICE pin'],
  [
    /^(.+) 的 SPICE 模型未覆盖全部符号引脚$/,
    'The SPICE model for $1 does not cover every symbol pin.',
  ],
  [
    /^(.+) 的实例值或符号与库不符，请核对标称值 (.+)$/,
    'The value or symbol for $1 differs from the library. Verify $2.',
  ],
  [/^(.+) 须有且仅有两个引脚 1、2$/, '$1 must have exactly two pins, 1 and 2.'],
  [/^(.+) 的 SPICE 模型尚未复核$/, 'The SPICE model for $1 is awaiting review.'],
  [/^(.+) SPICE 文件 SHA-256 不符$/, 'SPICE file SHA-256 mismatch for $1.'],
  [/^(.+) 模型记录 SHA-256 不符$/, 'Model record SHA-256 mismatch for $1.'],
  [
    /^(.+) 模型与自有库料号、修订、符号、封装或来源不符$/,
    'Model $1 differs from the library part, revision, symbol, footprint or source.',
  ],
  [/^(.+) 模型声明无效$/, 'Invalid model declaration for $1'],
  [/^无法读取模型库 (.+)$/, 'Cannot read model library $1'],
  [/^CircuitCraft 求解失败 \((.+)\)$/, 'CircuitCraft solver failed ($1)'],
  [
    /^CircuitCraft 需要 (\d+) 个未知量，超过 256，请缩小电路范围$/,
    'CircuitCraft needs $1 unknowns. Reduce the circuit to at most 256.',
  ],
  [
    /^本电路最多支持 (\d+) 个采样点，含激励折点和终点。请增大输出间隔或缩小电路范围$/,
    'Limit $1 samples including breakpoints and the endpoint. Increase the interval or reduce the circuit.',
  ],
];

export function circuitDiagnostic(raw: string) {
  if (!raw) return '';
  const message = raw.replace(/^Error: /, '');
  if (document.documentElement.lang !== 'en') {
    if (/singular|floating/i.test(message) && !/\p{Script=Han}/u.test(message))
      return '矩阵奇异或存在浮空节点。';
    return message;
  }
  if (!/\p{Script=Han}/u.test(message)) return message;
  // Some errors wrap another diagnostic, whereas a reference may itself
  // contain a middle dot. Only segment at the known prefix delimiter.
  const [title, ...extra] = message.split(' · ');
  let text = messages.get(title);
  if (!text) {
    for (const [pattern, replacement] of templates) {
      if (pattern.test(message)) return message.replace(pattern, replacement);
      if (pattern.test(title)) {
        text = title.replace(pattern, replacement);
        break;
      }
    }
  }
  if (!text) {
    const label = t(title);
    if (label === title) return 'Circuit check failed. See the original diagnostic.';
    text = label;
  }
  if (
    ['无法确认自有器件库', '原理图电气检查未通过'].includes(title) &&
    /\p{Script=Han}/u.test(extra.join(''))
  )
    return text;
  return [text, ...extra].join(' · ');
}
