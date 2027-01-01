# <img src="./src-tauri/icons/icon.png" alt="" width="48" align="center"> Waytok

[![Linux](https://github.com/purilin/waytok/actions/workflows/check.yml/badge.svg)](https://github.com/purilin/waytok/actions/workflows/check.yml)
[![Nix](https://github.com/purilin/waytok/actions/workflows/nix.yml/badge.svg)](https://github.com/purilin/waytok/actions/workflows/nix.yml)

Waytok 是面向 Wayland 的本地自动化桌面应用。用 Vue 3 和 Material Design 3 风格的明暗界面编辑任务，Rust 负责截图、检测和动作调度，Tauri 2 提供本地窗口与文件选择。

例如，在第二个 Wayland 会话里等一个「完成」按钮出现，单击按钮中心，等待半秒，再按 Return。你可以保存多份任务，每个应用进程同时运行一个任务。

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

1. 选择目标会话。应用扫描 `$XDG_RUNTIME_DIR/wayland-*` 套接字，优先列出当前会话。新开嵌套会话后点刷新。
2. 选择固定位置，点「画面选点」。如果目标被遮住，勾选延迟截图，点击后在 3 秒内切到目标窗口，回到 Waytok 在截图上选点。
3. 先把鼠标改成「仅移动」，执行次数保持 1。点「试检测」核对标记，试检测不会发送任何动作。
4. 点击「运行」会先保存。默认留 3 秒切换焦点。第一次移动正确后，再改为单击、双击或增加其他动作。用上下箭头调整顺序。
5. 在顶部或「运行记录」查看结果。窗口有焦点时按 Esc，或点停止。持续运行前建议在合成器绑定以下命令作为全局急停。

```sh
pkill -USR1 -u "$(id -u)" -x 'waytok|[.]waytok-wrapped|waytok-cli|[.]waytok-cli-wra'
```

执行次数按整组动作成功完成计数，0 表示持续，未命中会一直轮询直到停止。检查间隔从本轮结束开始计算。对图片、颜色和 YOLO 可勾选「目标消失后再次出现才触发」，避免同一目标连续点击。启动时首次命中仍会触发。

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
- `once` 会等到检测成功并执行整组动作一次，`run` 按任务设置运行。进度写入标准错误，Ctrl+C 停止。两者都可以直接执行任务中的命令，请先检查来源。同一会话请避免同时启动 GUI 任务和 CLI 任务。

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
| 固定位置 | 整张桌面截图左上角为 (0, 0)，使用逻辑像素。越界时停止 |
| 颜色 | 从上到下逐行找第一个匹配像素。容差分别作用于 R、G、B |
| 图片模板 | 上传本机 PNG 或 JPEG，逐像素比较 RGB，取首个匹配矩形中心。请裁取小而独特、同等缩放的图块，透明通道不作遮罩 |
| YOLO | 选择本机 ONNX 文件，取指定类别或所有类别中置信度最高的框中心。类别从 0 开始，留空表示全部 |

YOLO 适用于 Ultralytics YOLOv8 / YOLO11 Detect 等原始输出。使用单输入 FP32 RGB `[1,3,S,S]`，默认 S 为 640，等比缩放、灰色补边并归一化到 0–1。第一个输出应为 FP32 `[1,4+C,N]`，前四项是输入像素单位的中心坐标和宽高，后面是各类别概率。请关闭内嵌 NMS。不支持 YOLOv5 独立 objectness、分割、姿态或端到端框列表。模型需自行提供。

- 鼠标支持左键、右键、中键、双击和移动。每步可独立设置相对命中点偏移，负数向左或向上。同一组动作共用本轮命中位置。
- 键盘支持 `Return`、`Escape`、`ctrl+shift+s` 等 XKB 键名，修饰键为 ctrl、alt、shift、logo。文字输入独立成步，实际效果取决于目标应用和输入法。键盘发送给该会话当前焦点窗口。
- 自定义命令交给当前用户的 `sh -c`，可读取 `WAYLAND_DISPLAY`、`WAYTOK_X`、`WAYTOK_Y`。例如 `notify-send "命中 $WAYTOK_X, $WAYTOK_Y"`（需安装 notify-send）。仅运行信任的脚本，避免后台化。命令有普通用户的全部权限，其他 IPC 如 D-Bus 仍可能指向原桌面。
- 任一步失败即结束，已执行的动作不会回滚。停止会中断等待、终止运行中的命令进程组。已发送的点击和按键无法撤回，截图和模型推理可能需等当前调用返回。

## Wayland 兼容性

需要用户会话允许截图和对应的输入协议。已覆盖无头 Sway。不同合成器、权限策略、显示器布局会影响功能，建议先试检测和仅移动。

| 能力 | 依赖 |
| --- | --- |
| 会话探测 | wayland-utils 的 wayland-info 和 coreutils 的 timeout |
| 每轮截图（包括固定点） | grim -s 1，需要合成器支持该版本 grim 的截图协议 |
| 鼠标 | zwlr_virtual_pointer_manager_v1，由 Rust 直连目标套接字 |
| 组合键、文本 | wtype 与 zwp_virtual_keyboard_manager_v1 |
| 模型推理 | ONNX Runtime 动态库，Nix 包和开发壳已设置 ORT_DYLIB_PATH |

GNOME、KDE 等环境可能缺少所需协议。不会自动退回全局设备注入。显示器之间的空白区域、分数缩放或布局变化可能导致坐标偏差。用 `WAYLAND_DISPLAY=wayland-1 wayland-info` 检查选定会话。切换会话不会迁移 Waytok 窗口。

任务保存在 `${XDG_CONFIG_HOME:-$HOME/.config}/io.github.purilin.waytok/tasks.json`。本地明文保存文本、路径及命令，避免写入密码。模板和模型只保存路径。截图不写入任务文件。最近一次运行的 60 条记录仅保存在内存。关闭窗口前请保存草稿。如果其他窗口已更新任务列表，保存会被拒绝，请保留草稿内容并重开窗口读取新配置。

## 开发与验证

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
cargo build --locked --manifest-path src-tauri/Cargo.toml
nix build
```

其他 Linux 发行版可参考 [.github/workflows/check.yml](.github/workflows/check.yml) 安装 WebKitGTK 4.1、GTK 3 开发依赖和 Node 22，另需 Rust 稳定版及上述运行工具。ONNX 模式请将 `ORT_DYLIB_PATH` 设为 libonnxruntime.so 的绝对路径。单独运行 Vite 没有桌面 IPC。

模块边界、测试记录与后续事项见 [WORKLOG.md](WORKLOG.md)。
