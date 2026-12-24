# PCBCraft · macOS installation / macOS 安装

**Apple silicon · macOS 13+** · [Releases](https://github.com/xingxingRealzyx/pcbcraft/releases) · [Build from source](https://github.com/xingxingRealzyx/pcbcraft/blob/main/README.en.md) · [源码构建](https://github.com/xingxingRealzyx/pcbcraft/blob/main/README.md)

Use the public preview for Apple silicon Macs. Windows and Intel Mac installers are not included in this release. If the assets below are unavailable, follow the source build guide.

本预览包适用于 Apple 芯片 Mac。该版本暂未提供 Windows 和 Intel Mac 安装包。发布页尚未提供下列附件时，可按源码指南自行构建。

## 1. Verify the archive / 校验下载

Choose **v0.1.0-preview.1** on the Releases page. Save both files from the same release to a new folder. Run the following command in that folder before opening the ZIP.

在发布页找到 **v0.1.0-preview.1**，将该版本的两个附件存入同一个新文件夹。在终端进入该目录，解压前执行校验。

- `PCBCraft-0.1.0-preview.1-macos-arm64.zip`
- `SHA256SUMS`

```sh
shasum -a 256 -c SHA256SUMS
```

Expect `OK` for the ZIP. To verify the GitHub Actions build attestation, use a signed-in GitHub CLI with attestation support. Stop if a check fails.

ZIP 应显示 `OK`。还可使用已登录且支持构建证明的 GitHub CLI 复核发布来源。校验失败请停止安装。

The preview.1 attestation records the original repository name, `pcbcraft-public`. Keep that name in both flags when verifying this release.

**仅适用于 preview.1**。这版构建证明记录了改名前的仓库名，校验时下方两个参数都保留 `pcbcraft-public`。

```sh
gh attestation verify PCBCraft-0.1.0-preview.1-macos-arm64.zip \
  --repo xingxingRealzyx/pcbcraft-public \
  --signer-workflow xingxingRealzyx/pcbcraft-public/.github/workflows/release.yml
```

The binaries use ad hoc signatures. They have not been signed with an Apple Developer ID or notarized by Apple. If macOS blocks opening a file, keep the security settings in place and build from the public source.

这些程序使用临时签名，尚未经过 Apple Developer ID 签名和公证。若系统阻止打开，请保留安全设置并从公开源码构建。

## 2. Install / 安装

Extract the ZIP to get `PCBCraft/`. Drag `PCBCraft.app` into Applications and open it there. Keep the extracted folder for the CLI and examples. PCBCraft includes the OpenBasics R1 library with 124 generic parts and the CircuitCraft solver. The Mac preview works offline after installation. An existing managed library takes priority over the built-in catalog.

解压后得到 `PCBCraft/` 目录。将 `PCBCraft.app` 拖入「应用程序」后打开。请保留解压目录以使用命令行和示例。PCBCraft 随附 124 项通用器件的 OpenBasics R1 基础库和 CircuitCraft 求解器，安装后可离线使用。已安装的自有库优先。

## 3. Run the example / 运行示例

Open Terminal in a fresh, writable copy of the extracted `PCBCraft/` folder. The commands use the files under `bin/` and `examples/`.

在终端进入新解压且可写的 `PCBCraft/` 目录。命令使用其中的 `bin/` 和 `examples/`。

```sh
./bin/pcb parts list
sh examples/first-board.sh ./bin/pcb examples/routing.ndjson "$HOME/Desktop/First-board"
```

Use a new or empty destination folder. Open `First.PcbDoc` in the application. The script checks the saved board for zero airwires and writes six training Gerbers in `fabrication/`. These files are for learning only.

目标目录须为空或不存在。脚本保存并回读 `First.PcbDoc`，检查零飞线并输出 6 份教学 Gerber 至 `fabrication/`。可用应用打开该板，文件仅供练习。

## 4. Update or remove / 更新或移除

Store projects outside the installation folder. For updates, verify a fresh download, quit the app and keep the previous version until you have tested the new one. Remove the app and the extracted folder to uninstall. See `SOURCE.txt` in the preview for the source revision.

请把工程保存在安装目录之外。更新时重新下载并校验，退出应用，确认新版可用后再移除旧版。卸载时移除应用和解压目录。预览包中的 `SOURCE.txt` 记录构建所用的源码版本。

## 本地升级与回退验证

在 Apple 芯片 Mac 上可用两个不同的受信任构建做隔离演练。分别提供旧版和新版的应用与配套 CLI。不要运行来路不明的二进制文件。

```sh
bash release/check-upgrade-macos.sh "$old_app" "$old_pcb" "$new_app" "$new_pcb"
```

[脚本](release/check-upgrade-macos.sh)仅操作临时目录中的副本，检查签名与应用标识，模拟损坏候选包被拒绝，再切换版本并回退。每次用配套 CLI 复核同一张训练板的 DRC、连通性和文件摘要。结束后检查旧程序和 CLI 的内容摘要并删除临时数据。此测试没有启动安装器、写入「应用程序」或验证系统公证。

The local rehearsal uses trusted Apple silicon app and CLI pairs in a temporary directory. It checks the bundle identifier and signatures, rejects a damaged candidate, verifies board checks before and after the switch, and compares the restored files. Installer integration, publisher identity and notarization need separate verification.
