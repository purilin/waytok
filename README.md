# <img src="./src-tauri/icons/icon.png" alt="" width="48" align="center"> Waytok

[![Linux](https://github.com/purilin/waytok/actions/workflows/check.yml/badge.svg)](https://github.com/purilin/waytok/actions/workflows/check.yml)
[![Nix](https://github.com/purilin/waytok/actions/workflows/nix.yml/badge.svg)](https://github.com/purilin/waytok/actions/workflows/nix.yml)

Waytok 是面向 Wayland 的本地自动化桌面应用。用 Vue 3 和 Material Design 3 风格的明暗界面编辑任务，Rust 负责截图、检测和动作调度，Tauri 2 提供本地窗口与文件选择。

例如，在第二个 Wayland 会话里等一个「完成」按钮出现，单击按钮中心，等待半秒，再按 Return。你可以保存多份任务，每个应用进程同时运行一个任务。同一会话在 GUI 和 CLI 之间互斥，不同会话可各自运行任务。

## 安装

启用 Nix flakes 后直接运行，首轮构建会下载依赖并编译桌面程序。

```sh
nix run github:purilin/waytok
```

也可以在自己的 flake 输入里加入 Waytok，下面两个模块任选其一。将 `waytok` 作为 outputs 参数引入。

```nix
inputs.waytok.url = "github:purilin/waytok";
```

在 `nixosConfigurations.<主机名>` 的 modules 列表加入以下两项即可为全系统安装。

```nix
waytok.nixosModules.default
{ programs.waytok.enable = true; }
```

独立 Home Manager 则在用户配置的 modules 列表加入以下两项。通过 NixOS 集成 Home Manager 时，把模块放到对应用户的 imports 中。

```nix
waytok.homeManagerModules.default
{ programs.waytok.enable = true; }
```

模块只安装桌面入口、程序和运行依赖，不申请 uinput 权限，不会开机执行任务。支持通过 `programs.waytok.package` 覆盖包。更新 flake 锁并应用系统或用户配置后，从应用菜单或终端运行 `waytok`。

## 先试一次

1. 选择目标会话。应用扫描 `$XDG_RUNTIME_DIR/wayland-*` 与 `gamescope-*` 套接字，优先列出在线会话，同组内当前会话排在最前。新开嵌套会话后点刷新。
2. 在鼠标步骤选择「指定坐标」，点「画面选点」，直接在定格画面上点击。可以滚轮缩放，用放大镜瞄准像素。目标被遮住时，打开「留 3 秒切换窗口」再截取画面。
3. 先把鼠标改成「仅移动」，执行次数保持 1。切到「预览检测」核对坐标和各步编号。鼠标偏移后的目标会单独标注，越界会显示对应步骤。试检测不会发送任何动作。
4. 点击「运行」会先保存。默认留 3 秒切换焦点。第一次移动正确后，再改为单击或增加其他动作。用上下箭头调整顺序。运行时可以切换、编辑、保存任务。当前任务使用启动时的设置，修改下次生效。
5. 在顶部或「运行记录」查看结果。编辑器有焦点时按 Esc，或点停止。打开弹窗时 Esc 只关闭弹窗。持续运行前建议在合成器绑定以下命令作为全局急停。

```sh
pkill -USR2 -u "$(id -u)" -x 'waytok|[.]waytok-wrapped|waytok-cli|[.]waytok-cli-wra'
```

旧版用户请把急停快捷键改为上面的 `SIGUSR2`。WebKitGTK 会占用 `SIGUSR1`，新版 GUI 已避开该信号。

执行次数按整组动作成功完成计数，0 表示持续，未命中会一直轮询直到停止。新建检测任务默认每 33 毫秒检查一次，最低可设为 16 毫秒。未命中时，抓屏和检测用时计入间隔，完成动作后仍按设置冷却。等待触发块有独立的轮询间隔，超时时间设为 0 表示无限等待。运行栏的 Hz 包括块内的每次检测，和预览 FPS 分开统计。对图片、颜色和 YOLO 可勾选「目标消失后再次出现才触发」，避免同一目标连续点击。启动时首次命中仍会触发。

## 编排和复用流程

- **从头开始**可以放在条件分支、等待超时或循环内。执行到它会跳过剩余步骤，退出全部嵌套，重新检查任务入口。不会重复启动倒计时，不计本轮完成次数。若每次都会走到这里，任务会一直重试，按 Esc 可停止。
- **预制块**入口在每层「添加步骤」旁。可保存整段流程，或右键某一步保存它和所有子步骤。插入后得到独立副本，可改名、修改或删除。预制块和会话别名保存在当前应用的本机存储中，引用的模板、模型仍使用原文件路径。
- 点步骤名称可命名，右键可复制、改名或删除。展开「流程概览」点击节点定位，运行时按启动快照跟踪当前步骤。右键任务可排序、复制或运行，右键会话可设别名。
- Ctrl+S 保存，Ctrl+Enter 运行或停止，Ctrl+Z / Ctrl+Y 撤销或重做，Esc 先退出选点，再停止任务。

## 命令行调试

Nix 包同时安装 `waytok` 和 `waytok-cli`。CLI 不启动窗口。可使用 GUI 已保存的任务，或把 `WAYTOK_TASKS` 指向一份 JSON 数组文件。没有安装时，在仓库里运行 `cargo run --manifest-path core/Cargo.toml --bin waytok-cli -- sessions`，末尾替换为所需子命令即可。

```sh
waytok-cli sessions
waytok-cli list
waytok-cli capture wayland-1 frame.png
waytok-cli check "完成后确认"
waytok-cli check "完成后确认" wayland-1
waytok-cli once "完成后确认"
waytok-cli run "完成后确认"
```

- `sessions` 输出 JSON，显示当前会话、连接状态及协议能力。只找到套接字不代表有操作权限。
- `list` 列出 ID、名称和绑定的会话。重名时请使用 ID。`check`、`once`、`run` 最后可附加会话名临时覆盖目标，不修改保存的任务。
- `capture` 保存一张 PNG，不覆盖已存在的文件。`check` 立即检测一帧并输出 JSON。命中返回 0，未命中返回 2，运行错误返回 1。
- `once` 会等到检测成功并执行整组动作一次，`run` 按任务设置运行。进度写入标准错误，Ctrl+C 停止。两者都可以直接执行任务中的命令，请先检查来源。同一会话已有任务时，新任务会被拒绝。只读的 `capture` 和 `check` 仍然可用。

下面的调试任务只等待 100 毫秒，适合验证截图和调度。将内容保存成 `demo.json`，执行 `WAYTOK_TASKS=./demo.json waytok-cli check demo wayland-0`。

```json
[
  {
    "id": "demo", "name": "试检测", "display": "wayland-0",
    "trigger": { "kind": "point", "x": 100, "y": 100 },
    "actions": [{ "kind": "wait", "ms": 100 }],
    "delay": 0, "interval": 1000, "count": 1, "edge": false
  }
]
```

## 检测与动作

| 条件 | 命中规则 |
| --- | --- |
| 始终执行 | 直接编排动作即可。旧版固定位置条件仍提供命中坐标 |
| 颜色 | 从上到下逐行找第一个匹配像素。容差分别作用于 R、G、B |
| 图片模板 | 框选画面或选择本机 PNG 或 JPEG，返回匹配矩形中心。透明度低于 128 的像素忽略 |
| YOLO | 选择本机 ONNX 文件，取指定类别或所有类别中置信度最高的框中心。类别从 0 开始，留空表示全部 |

### 从画面制作模板

从顶部或检测步骤点击「预览检测」，或进入「分屏视图」，画面会自动刷新。开启「实时叠加检测」会逐帧标注目标。实时预览以 30 FPS 为上限，实际速度受会话刷新率、编码和叠加检测耗时影响。定格、选点、取色和裁切使用原始分辨率。启动任务时暂停拉帧，运行期间仍可点「实时预览」恢复。预览使用当前编辑的条件，任务使用启动快照。窗口隐藏时暂停，失焦不暂停。

选择「图片模板」→「框选模板」，在画面上拖出有辨识度的图块，点「保存为模板」。从目标画面首次裁切的模板默认使用「快速 1:1」。目标有缩放变化时选「智能多尺度」，需要按颜色容差统计像素命中率时选「精确容差」。用「框选检测区域」缩小搜索范围通常更快。已有任务保留原有模式和间隔。

只将框选区域保存为 PNG，单张上限 64 MiB，默认位于 `${XDG_DATA_HOME:-$HOME/.local/share}/io.github.purilin.waytok/templates/`。模板文件仅当前用户可读写。保存模板后记得保存任务。放弃草稿或删除任务时图片仍保留，清理前请检查有无其他任务引用。

### YOLO 模型

支持 Ultralytics YOLOv8 / YOLO11 Detect 等 ONNX 模型。模型需自行提供。使用单输入 FP32 RGB `[1,3,S,S]`，默认 S 为 640。等比缩放、灰色补边并归一化到 0–1。固定输入尺寸的模型需要在「模型选项」里填入对应边长。

第一个输出应为 FP32，以下两种格式均使用模型输入图上的像素坐标。

- 原始检测输出 `[1,4+C,N]`，前四项是中心坐标和宽高，后面是各类别概率。要求 N 大于 4+C。
- 已完成 NMS 的框列表 `[1,N,6]`，每行是 `x1,y1,x2,y2,置信度,类别编号`。支持 N 大于 6 的导出，忽略补齐的空框。

不支持 YOLOv5 独立 objectness、归一化坐标框、分割或姿态模型。试检测会重新加载模型，连续运行期间模型只加载一次。

### 动作与停止

- 鼠标支持左键、右键、中键和移动。可指定画面坐标、原地点击，或使用检测命中点并设置偏移。坐标从画面左上角 (0, 0) 开始。
- 键盘支持 `Return`、`Escape`、`ctrl+shift+s` 等 XKB 键名，修饰键为 ctrl、alt、shift、logo。文字输入独立成步，实际效果取决于目标应用和输入法。键盘发送给该会话当前焦点窗口。
- 自定义命令交给当前用户的 `sh -c`，可读取 `WAYLAND_DISPLAY`、`WAYTOK_X`、`WAYTOK_Y`。例如 `notify-send "命中 $WAYTOK_X, $WAYTOK_Y"`（需安装 notify-send）。仅运行信任的脚本，避免后台化。命令有普通用户的全部权限，其他 IPC 如 D-Bus 仍可能指向原桌面。
- 任一步失败即结束，已执行的动作不会回滚。停止会中断等待、终止运行中的命令进程组。已发送的点击和按键无法撤回，截图进程和模板扫描可中断。模型初始化、推理和图像解码可能需要等当前调用返回。

## Wayland 兼容性

需要用户会话允许截图和对应的输入协议。已覆盖无头 Sway 与 Gamescope（`gamescope-*`）。不同合成器、权限策略、显示器布局会影响功能，建议先试检测和仅移动。

| 能力 | 依赖 |
| --- | --- |
| 会话探测 | Rust 直接读取 Wayland 注册表，需要 Linux 的 /proc/self/fd |
| 实时预览与任务抓屏 | 单输出优先使用 zwlr_screencopy 和共享内存，其他情况回退 grim -s 1。Gamescope 使用 gamescope_control v3+ 的 NV12，布局不兼容时回退 PNG |
| 鼠标 | zwlr_virtual_pointer_manager_v1（标准 Wayland）或 libei/EIS `gamescope-*-ei`（Gamescope），由 Rust 直连目标套接字 |
| 组合键、文本 | wtype 与 zwp_virtual_keyboard_manager_v1，或 Gamescope EIS（非 ASCII 文本经 gamescope_input_method） |
| 模型推理 | ONNX Runtime 动态库，Nix 包和开发壳已设置 ORT_DYLIB_PATH |

**升级提醒**：单显示器原生抓屏使用物理像素。若 Wayland 使用分数缩放，旧版按逻辑像素保存的坐标、区域和模板可能需要在预览中重新选取。

GNOME、KDE 等环境可能缺少所需协议。不会自动退回全局设备注入。显示器之间的空白区域、分数缩放或布局变化可能导致坐标偏差。用 `waytok-cli sessions` 检查协议。任务会在每轮截图和每步动作前核对会话套接字，发现会话断开或同名套接字被替换时停止。切换会话不会迁移 Waytok 窗口。

任务保存在 `${XDG_CONFIG_HOME:-$HOME/.config}/io.github.purilin.waytok/tasks.json`。本地明文保存文本、路径及命令，避免写入密码。模板和模型只保存路径。截图不写入任务文件。最近一次运行的 60 条记录仅保存在内存。关闭窗口时若有未保存修改会先询问，确认退出会停止任务。如果其他窗口已更新任务列表，保存会被拒绝，请保留草稿内容并重开窗口读取新配置。

## 开发与验证

Nix 开发环境已包含 libjpeg-turbo。手动构建时需安装 TurboJPEG 开发库（Ubuntu 为 `libturbojpeg0-dev`）。

```sh
git clone https://github.com/purilin/waytok.git
cd waytok
nix develop
npm ci
npm run tauri dev
```

```sh
cargo test --locked --manifest-path core/Cargo.toml
cargo test --locked --manifest-path core/Cargo.toml --test onnx -- --ignored
cargo clippy --locked --manifest-path core/Cargo.toml --all-targets -- -D warnings
node --test src/tasks.test.js
npm run build
node .github/ui-smoke.mjs  # 需要 google-chrome
cargo build --locked --manifest-path src-tauri/Cargo.toml
nix build
```

其他 Linux 发行版可参考 [.github/workflows/check.yml](.github/workflows/check.yml) 安装 WebKitGTK 4.1、GTK 3 开发依赖和 Node 22，另需 Rust 稳定版及上述运行工具。ONNX 模式请将 `ORT_DYLIB_PATH` 设为 libonnxruntime.so 的绝对路径。单独运行 Vite 没有桌面 IPC。

模块边界、测试记录与后续事项见 [WORKLOG.md](WORKLOG.md)。
