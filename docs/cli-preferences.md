# 用 CLI 管理工作台偏好

`preferences.get`、`preferences.set` 和 `preferences.reset` 共用桌面端的偏好文件格式。每条命令都需要显式提供文件路径，可独立运行，无需打开工程或启动桌面。三个命令均不开放给 `--attach` 客户端。

## 从临时配置开始

以下示例创建独立的测试目录，在其中切换语言、主题、单位和快捷键。执行前请确保 `pcb` 已加入 PATH，或使用编译后的 `target/debug/pcb`。

```sh
profile="$(mktemp -d)/workbench.json"
pcb preferences get --path "$profile"
pcb preferences set --path "$profile" --changes '{"language":"en","theme":"dark","unit":"mil"}'
pcb preferences set --path "$profile" --changes '{"keys":{"width":"b"},"interval":180}'
pcb preferences get --path "$profile"
```

所有命令都返回完整的偏好对象。读取不存在的文件会返回默认值，不会创建文件。写入时父目录需要存在。修改只合并 `changes` 指定的字段，`keys` 按动作合并。恢复默认值会把完整的默认配置写入指定文件。

```sh
pcb preferences reset --path "$profile"
```

## 让桌面使用同一份配置

启动桌面进程时设置 `PCBCRAFT_PREFERENCES`，建议使用绝对路径。下面的命令从仓库根目录启动已编译的桌面程序。

```sh
PCBCRAFT_PREFERENCES="$profile" target/debug/pcb-app
```

设置环境变量后，工作台会在初始化时读取文件。在设置中心编辑本机偏好会按操作顺序写回同一文件。CLI 在桌面运行过程中修改的内容可以在重启桌面后完整载入。没有后台文件监听。未设置环境变量时，工作台继续使用自己的 `localStorage`。两种存储方式相互独立，切换模式不会迁移或覆盖另一侧的偏好。CLI 始终使用 `--path` 指定的文件。

## 支持的字段

| 字段 | 可选值 | 默认值 |
|---|---|---|
| `language` | `zh`、`en` | `zh` |
| `theme` | `system`、`light`、`dark` | `system` |
| `unit` | `mm`、`mil` | `mm` |
| `density` | `normal`、`compact` | `normal` |
| `layout` | `design`、`review`、`focus` | `design` |
| `keys` | 按动作分配快捷键 | 见下表 |
| `snapshots` | JSON 布尔值 | `true` |
| `interval` | 整数秒数 30、60、180、300 | 60 |

| 动作 | 功能 | 默认按键 |
|---|---|---|
| `select` | 选择 | `v` |
| `fit` | 适合窗口 | `f` |
| `route` | 交互布线 | `x` |
| `measure` | 测量 | `m` |
| `width` | 线宽来源 | `w` |
| `filter` | 选择过滤 | `q` |

每项快捷键为单个小写英文字母，六项不能重复。`r`、`l` 分别保留给旋转和锁定线宽，`v` 只能分配给 `select`。交换按键时请在同一次修改中提交相关动作。

`unit` 控制工作台属性及坐标显示。原生设计的几何量仍按整数纳米保存。`snapshots` 和 `interval` 控制桌面的恢复快照，CLI 本身不会启动定时任务。各板图的布线规则、图层状态和仿真参数保留在各自的文档或视图中。

## 校验与恢复

- 仅支持普通文件。读写会拒绝目录、符号链接、无效 JSON、未知字段、重复字段、不合法的选项和快捷键冲突。
- 修改和重置都会先校验现有文件。写入前再次核对原内容，避免覆盖校验后发生的外部更改。发生冲突时请重新读取，再决定要合并的字段。
- 损坏的文件不会被重置操作覆盖。可以先保留原件，再修复文件或指定一个新路径。桌面读取失败时使用临时默认设置，写入失败时保留窗口内的选择并显示提示。修复文件后再次编辑偏好会重试尚未写入的字段。

相关命令发现及验证方法见 [CLI 能力覆盖](cli-coverage.md)。
