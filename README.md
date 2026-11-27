# ThatGameLauncher

[![CI](https://github.com/Shaun-Fong/ThatGameLauncher/actions/workflows/ci.yml/badge.svg)](https://github.com/Shaun-Fong/ThatGameLauncher/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/Shaun-Fong/ThatGameLauncher)](https://github.com/Shaun-Fong/ThatGameLauncher/releases)

一个原生 Win32 的游戏启动器：启动前先校验游戏目录，校验不通过就不启动。

- 单个 exe，静态 CRT，不依赖 VC++ 运行库
- Release 体积约 0.8 MB，冷启动约 0.11–0.23 秒
- 不引入 GUI 框架，只用 Windows 自带的 User32 / ComCtl32 / BCrypt
- 支持存档备份与导入：把 `data\7952987A\saves` 导出为 ZIP，或从 ZIP 恢复
- 深色分页界面，背景使用 `xbs_splash.png`

## 界面

窗口固定 1120×520（96 dpi 基准），采用紧凑布局：右侧是四个分页按钮，底部左侧是状态与进度条，右下角是主启动按钮；深色背景上统一使用白色文字。窗口不显示系统标题栏，版本号以小字放在顶部 `THAT GAME LAUNCHER` 标题末尾，拖动顶部区域可移动窗口；内容面板、侧栏与底栏使用 85% 透明度，让背景图透出。

- **启动**：游戏目录、victory.exe、当前校验模式、内置基线摘要，以及 `--console series-s` 开关与 **启动参数…**；点右下角 **启动游戏** 开始。
- **校验**：三种校验模式、立即校验、基线来源/创建时间、当前文件与文件计数。
- **存档**：导入存档、备份存档，以及两者会如何处理 `7952987A` 和 `saves` 的说明。
- **设置**：数据目录、缓存目录、打开日志，以及配置文件路径。

背景图来自 `xbs_splash.png`，构建时使用压缩后的 `xbs_splash_bg.jpg` 嵌入 exe；主题为深色，所有按钮和分页项自绘。界面文案与仓库地址在右侧栏，点 **GitHub 仓库 ↗** 打开项目主页。

## 它校验什么

启动器只有两个路径输入：

1. **游戏目录**：递归扫描目录内所有文件，与基线（内置或本地）比对。文件名以 `.torrent` 结尾的文件会被忽略（大小写不敏感），不计入基线，也不会报告为缺失或多余。
2. **victory.exe**：任意位置，只检查文件是否存在。

游戏主程序固定为 `<游戏目录>\game_scarlett_master.exe`，它已经包含在游戏目录的全量校验里，因此没有单独的路径输入。

校验会报告四类问题：

| 类型 | 含义 |
| --- | --- |
| 缺失 | 基线里有、当前目录里找不到 |
| 内容不同 | SHA-256 与基线不一致 |
| 多余文件 | 当前目录里有、基线里没有 |
| 无法读取 | 权限、占用或 I/O 错误 |

有任一问题，或用户取消，启动按钮都不会启动游戏。

## 三种校验模式

### 快速校验（默认）

对每个文件先比较 **大小 + 修改时间**：

- 两者都与基线一致：直接通过，不读文件内容。
- 不一致：再计算该文件的 SHA-256；内容一致则只记一条提示，内容不同才判失败。

这样日常启动只需要扫描元数据，在机械盘上通常是秒级；只有被动过的文件才会真正读盘。

### 完整校验

对全部文件计算 SHA-256。208 GB 的游戏目录在约 88 MB/s 的机械盘上需要 **40–60 分钟**，SSD 会快很多。界面上会先弹出确认。

> 快速校验无法发现“大小和修改时间都被刻意保留”的篡改；需要这种强度时请使用完整校验。

### 跳过校验

不读取任何游戏文件，点 **启动游戏** 直接启动 victory。适合已经确认文件无误、只想快速进游戏的场景。此时启动器不再提供完整性保护。

## 第一次使用

1. 把 `ThatGameLauncher.exe` 放到一个独立目录（不要放进游戏目录，数据/缓存也不要放进去）。
2. 选择游戏目录，选择 `victory.exe`。
3. 直接点 **启动游戏** 即可：程序内置了发布时对 109 个文件生成好的基线，默认做快速校验。第一次使用不需要再花 40–60 分钟建立基线。
4. 本版本不提供“建立 / 重建基线”按钮。内置基线只包含发布时那份游戏目录的状态；游戏更新后，可以改用“跳过校验”，或由开发者运行 `tools\gen_embedded_baseline.py` 重新生成内置基线并重新编译。

如果启动器目录下已经放有 `baseline.sha256`，程序仍会优先使用它；该文件需要由外部工具生成，当前界面不提供生成入口。

## 启动游戏时做了什么

行为对齐参考的 `Play.cmd`：

- 工作目录设为 `victory.exe` 所在目录；
- 先清除从父进程继承的所有 `VICTORY_*` 环境变量；
- 设置用户在“启动参数”窗口里配置的环境变量（默认只有 `VICTORY_LOG=info`）；
- 设置 `VICTORY_GAME_DIR`、`VICTORY_DATA_DIR`、`VICTORY_CACHE_DIR`；
- 只检查 `victory.exe` 与游戏主程序是否存在，不检查 `victory.exe` 同目录的 `D3D12` 文件夹或 `D3D12Core.dll`；
- 执行：

```text
victory.exe run "<游戏目录>\game_scarlett_master.exe" --execute
```

勾选“启动参数附加 `--console series-s`”后会追加：

```text
--console series-s
```

victory 的 stdout / stderr 会写入 `logs\victory-<时间>.log`，启动器本身不显示控制台窗口。游戏退出后，启动器会恢复窗口并显示退出码。

## 启动参数

点击主界面的 **启动参数…** 打开设置窗口。每行一个 `KEY=VALUE`，空行会被忽略；键不区分大小写，且不能重复。默认只带一条：

```text
VICTORY_LOG=info
```

窗口下方的 **导入** / **导出** 使用扁平 JSON 对象，例如：

```json
{
  "VICTORY_LOG": "info",
  "VICTORY_AMBIENT": "0.8",
  "VICTORY_TEXTURE_NO_WAIT": "1"
}
```

JSON 里的数字、布尔值和 `null` 会转换成字符串。导入会替换当前编辑框内容，导出会先校验当前文本再写文件；保存后才写入 `launcher.ini` 的 `launch_params`。

每次点击 **启动游戏**、真正启动 victory 之前，启动器会检查 `<victory.exe 所在目录>\config.json`：

- 文件不存在：忽略，使用当前启动参数；
- 存在且当前参数为空：直接导入，然后启动；
- 存在且键集合相同：静默采用文件里的值；
- 存在但键集合不同：弹出“启动参数不一致”，询问是否用 `config.json` 重新导入；选择“否”则保留当前参数继续启动；
- 文件无法读取或 JSON 无效：弹一次警告，保留当前参数继续启动。

`launch_params` 在 `launcher.ini` 中存为单行 JSON，便于手工检查。

## 存档备份与导入

数据目录下的 `7952987A` 是游戏存档目录；数据目录根下还可能存在一个旧的 `saves` 目录。主界面提供两个按钮：

- **备份存档**：选择保存位置并输入文件名，只打包 `data\7952987A\saves`；ZIP 顶层仍保留 `7952987A\` 和 `7952987A\saves\`，`7952987A` 里的其他内容（例如 `storage`）不会写入备份。目标文件已存在时会先询问是否覆盖。
- **导入存档**：选择一个 ZIP，程序先解压到数据目录下的临时目录，并检查 ZIP 顶层是否有 `7952987A`：
  - 有：先删除 `data\7952987A` 和 `data\saves`，再把 ZIP 里的 `7952987A` 移入；
  - 没有：把 ZIP 内的顶层文件和目录合并进数据目录，不删除现有存档。

导入前会弹确认框，说明操作不可撤销。数据目录不存在时会自动创建。解压只接受普通文件/目录，拒绝路径穿越和符号链接，解压总量上限 8 GiB；ZIP 内其他顶层内容在“有 7952987A”模式下会被忽略并记入结果。游戏运行期间两个按钮不可用，避免读写冲突。

## 文件与目录

所有运行时文件都在启动器 exe 所在目录：

```text
ThatGameLauncher.exe
launcher.ini         配置
baseline.sha256      可选的本地基线（优先于内置基线；需自行放置）
data\                默认 VICTORY_DATA_DIR；存档目录为 data\7952987A
cache\               默认 VICTORY_CACHE_DIR
logs\                校验与 victory 输出日志
```

内置基线在编译时由 `baseline_embedded.txt` 嵌入 exe，不需要随程序分发额外文件。

`launcher.ini` 示例：

```ini
game_dir=D:\GTA6.Xbox.v1.0.2.1-CYBERLEEK
victory_exe=D:\VIctory-work\fxceless\target\release\victory.exe
data_dir=D:\ThatGameLauncher\data
cache_dir=D:\ThatGameLauncher\cache
verify_mode=quick
console_series_s=0
launch_params={"VICTORY_LOG":"info"}
```

- 相对路径以启动器目录为基准。
- `verify_mode` 可取 `quick`、`full` 或 `skip`。
- 数据目录、缓存目录必须在游戏目录之外；启动器会拒绝位于游戏目录内的配置，避免游戏运行时写入的文件污染基线。
- 基线文本格式：首行版本头，随后每行 `sha256<TAB>size<TAB>mtime<TAB>相对路径`。它保存的是“这份目录当时的样子”，不是数字签名。

## 构建

需要 Rust（MSVC 工具链）和 Windows SDK：

```powershell
cargo test
cargo build --release
```

产物：`target\release\ThatGameLauncher.exe`。

编译前需要存在 `baseline_embedded.txt`（内置基线，格式与 `baseline.sha256` 相同）；它由 `tools\gen_embedded_baseline.py` 对目标游戏目录生成。没有这个文件时 `include_str!` 会导致编译失败。窗口与 exe 图标来自 `logo.ico`，由 `logo.png` 生成；修改图标后需要重新生成 `logo.ico` 再编译。

项目已配置：

- `-C target-feature=+crt-static`：静态 CRT，目标机器不需要 VC++ 运行库；
- `opt-level = "s"`、fat LTO、`codegen-units = 1`、`panic = "abort"`、`strip = true`；
- 通过 `embed-manifest` 嵌入 Common Controls v6、Per-Monitor V2 DPI 与 long path 支持；
- 通过 `winresource` 把 `logo.ico` 编译进 exe 资源，窗口和任务栏使用同一图标。

## 持续集成与发布

仓库包含两个 GitHub Actions 工作流：

- [`.github/workflows/ci.yml`](.github/workflows/ci.yml)：在 `windows-latest` 上运行 `cargo fmt --check`、`cargo test` 和 `cargo build --release`，并上传可执行文件 artifact。
- [`.github/workflows/release.yml`](.github/workflows/release.yml)：推送 `v*` 标签时触发。先检查标签与 `Cargo.toml` 的 `version` 一致，再运行测试、构建 release，生成包含 `ThatGameLauncher.exe`、`README.md`、`LICENSE` 的 ZIP 和 `SHA256SUMS.txt`，最后创建 GitHub Release。

发布新版本时同步修改 `Cargo.toml` 的 `version`，然后打标签：

```powershell
# 例如 Cargo.toml 中为 version = "1.1.0"
git tag v1.1.0
git push origin v1.1.0
```

标签与 `Cargo.toml` 版本不一致时，发布工作流会直接失败，避免生成错误版本号的 Release。

## 已知限制

- 基线（内置或本地）都是快照：能发现意外损坏、替换、缺失文件，但不能防御同时篡改基线/exe 的攻击者；需要更强保证时应使用签名。
- 跳过校验模式不提供任何完整性保护。
- 游戏目录里新增文件会判失败。如果游戏自身会往目录里写文件，需要把写入目录移出去，或改用跳过校验。
- 快速校验只保证“元数据没变或内容没变”，不保证元数据可信。
- 内置基线带有生成时的文件修改时间。换一台机器、重新解压或复制游戏后，修改时间通常会变，快速校验会把这些文件逐个退化为 SHA-256，等同于做一次完整校验；此时可以改用完整校验，或由开发者重新生成内置基线。
- 内置基线生成工具是单线程顺序读，这是为了在机械盘上避免并行读导致的寻道抖动。

## 测试

当前单元测试覆盖 SHA-256 已知向量、文件哈希、目录扫描、`.torrent` 忽略、基线/断点往返、非法基线拒绝、相对路径穿越拒绝、路径包含判断与格式化函数，启动参数的 JSON/行解析与校验，以及仅含 `7952987A\saves` 的存档 ZIP 备份后回导、根目录合并、压缩包路径穿越拒绝、缺少 saves 时拒绝备份。

```text
cargo test
# 27 passed
```

手工冒烟测试覆盖：内置基线快速校验、快速校验通过/失败、完整校验、跳过校验直接启动、启动游戏与退出码、游戏退出后窗口恢复、数据目录位于游戏目录内时拒绝启动、真实 208 GB 游戏目录的快速校验、窗口图标与可点击仓库链接、通过保存对话框备份存档、通过文件对话框导入存档并校验结果、启动参数窗口的编辑与保存。

## 许可证

本项目采用 GNU General Public License v3.0（`GPL-3.0-only`）。完整协议文本见 [LICENSE](LICENSE)。
