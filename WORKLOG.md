# Waytok 工作日志

## 2027-01-01 · 设计决策

空仓库起步，先按以下职责分层。
- core/model 定义任务、条件、动作和校验。输入是「在哪个会话、何时、做什么、重复几次」。
- core/vision 只读 RGB 帧，返回逻辑坐标和匹配分，模型和模板按运行周期复用。
- core/desktop 处理 Wayland 会话、截图和输入。所有进程显式指定会话，绝不切换全局环境或回退到全局 uinput。
- core/runner 管理单个活动任务、可中断等待、状态和最近日志。串行动作，避免键鼠交错。
- src-tauri 只负责 IPC、配置持久化与窗口生命周期。Vue 编辑草稿、预览命中、展示运行状态。
- nix 提供开发壳与 NixOS、Home Manager 安装入口。

## 2027-01-01 · 实现与交接

- 第一阶段完成任务模型、Rust 调度、RGB 检测与 ONNX。通过 `WAYLAND_DISPLAY` 指定子进程目标，清除继承的 `WAYLAND_SOCKET`。使用 grim 的 1 倍逻辑尺寸与虚拟鼠标 extent 对齐。
- 第二阶段实现 Tauri 2 IPC、Vue 任务库、取点取色、动作排序、延迟预览、运行记录与明暗主题。保存时在配置目录写临时文件再替换，读失败时禁止覆盖。命令在 GUI 运行前询问确认。
- 第三阶段添加 Nix flake、两个模块、应用菜单和 CI。锁定 npm、两个 Cargo 工程及 nixpkgs。核心工程独立，便于离线测试和 CLI 调试。
- 本轮追加 CLI 与应用图标。两份 Cargo 清单共用 `core/src/bin/waytok-cli.rs`，开发时可单独编译核心 CLI，发布时 Tauri 工程一次构建两个可执行文件。图标原稿由 imagegen 生成，导出 256×256 RGBA PNG 供窗口、菜单、侧栏共用。
- 仓库为 [purilin/waytok](https://github.com/purilin/waytok)，主分支 main。原始环境本地 .git 不可写，使用 GitHub 接口递交，分支移动时检查上一提交。接手时以远端 main 为准。

### 验证路径

- 核心单测覆盖模板边缘、阈值、类别过滤、补边、偏移、按键参数、进程组停止、互斥。CLI 集成测试覆盖列表和重名拒绝。前端 Node 测试覆盖草稿隔离与截图缩放坐标。
- 本地 ONNX Runtime 1.27.1 加载合成图得到了预期中心点。没有训练权重，尚未测真实检测精度。必要时用真实模型在目标机器运行 `waytok-cli check`。
- Linux CI 通过无头 Sway 双实例验证不同分辨率、截图、输入请求、命令环境和次数。验证了协议调用成功，未观察具体应用内的点击效果。Vue 冒烟测试使用 Chrome 和内存 IPC，覆盖修改条件、添加动作、保存、运行、停止。
- 本地使用锁定的 nixpkgs 和独立模块求值验证 NixOS、Home Manager 及开发壳。完整构建在 GitHub Actions 运行，见 [Nix 构建记录](https://github.com/purilin/waytok/actions/workflows/nix.yml) 与 [Linux 构建记录](https://github.com/purilin/waytok/actions/workflows/check.yml)。
- 原环境沙箱禁止网络和真实 Wayland 连接，未直接操作用户桌面。agy 两次均以新会话尝试，因禁止本地监听而未启动，未生成待清理的审查会话。后续审查每轮独立启动，只清理本项目创建的旧审查会话。

### 本轮审查处理

两位独立上下文的 GPT-6.3 Astra 代理检查了桌面集成与 CLI。按审查结果，将任务存取移到 core/store，写入前加文件锁、比对已读列表、校验任务，避免旧窗口或无效组合键覆盖数据。Wayland 同步改为有超时且可取消的等待。回归测试包含过期保存、无效键名和模拟无响应套接字。GUI 与 CLI 共用 SIGUSR1 停止标志，README 给出了同时覆盖两类入口的示例。

后续可优先检查真实多显示器布局、用户合成器的输入协议和大模板匹配耗时。不同进程仍可并发运行，建议同一会话只启动一份任务。模型推理期间的停止在本帧完成后生效。

## 2027-01-01 · 白底图标与第二轮复审

### 交接与决策

- 本地已恢复正常 Git 工作树，`origin` 指向 `git@github.com:purilin/waytok.git`。本轮用 SSH 正常推送。窗口、侧栏、README 和 Nix 桌面入口共用新的白底深绿指针图标。
- agy 权限复测通过。第一次计划模式没有取得代码读取权限，清理后另开独立会话，直接提供源码，获得完整复审。两次均按本轮会话 ID 单独删除，未清理用户的其他会话。后续仍需每次新建、结束后精确删除。
- 四个独立的 GPT-6.3 Astra 上下文分别检查检测与动作、任务编辑体验、Wayland 探测、模板框选。主线合并审查意见并验证。保留每进程一个运行任务，允许其他任务编辑和预览。不同进程可运行在不同会话，同一会话的任务互斥。
- 未放宽到扫描运行目录下所有套接字，自动发现仍只检查 `wayland-*`。协议探测改为 Rust 直连，依赖 Linux 的 `/proc/self/fd`，删除运行时对 wayland-info 与 timeout 的依赖。截图由 grim 提供，若只缺少截图协议声明允许先试检测。缺少任务需要的键鼠协议时，GUI 禁用运行。
- 任务进入启动等待前加载模型及鼠标连接。截图等待和模板逐行比较可取消。保留逐像素容差匹配，避免未明确同意就放宽点击条件。新增从逻辑像素截图框选模板、保存选区和鼠标偏移预览。模型输入尺寸提前验证，增加 `[1,N,6]` 像素框解码。CLI 的 `WAYTOK_TASKS` 仍是调试覆盖，仅影响 CLI，不改变桌面配置位置。
- 启动窗口时实测 WebKitGTK 抢占信号 10。GUI 急停改为 SIGUSR2，CLI 兼容 SIGUSR1 和 SIGUSR2。更新已有快捷键时参照 README。未保存草稿关窗确认，取消后保留运行状态。打开弹窗时 Esc 优先关闭弹窗。
- 关键代码提交 `c768a1a`。首轮 Linux CI 暴露会话锁释放竞态，本地第 8 次并发回归复现。修复 `396a1cd` 使用显式 unlock 并用克隆描述符模拟继承，修复后连续 100 轮桌面测试通过。

### 复测记录

- 核心 12 项、CLI 2 项、Node 3 项、Clippy 与格式检查通过。原始 YOLO 输出用合成模型运行 ONNX Runtime，NMS 框用构造张量验证。真实权重和检测准确率尚未验证。
- `bash .github/headless.sh` 在临时运行目录启动两套独立 Sway，包含延时停止、同会话重复运行拒绝、输入与任务命令。另以 wev 作为接收端，确认收到 (310, 220) 左键按下和释放、Return 及 hello。用户实际桌面只探测协议，未截图、点击或输入文字。
- Chrome 生产构建冒烟覆盖 300×200 模板裁切、运行时切换任务、偏移编号与越界、取消和确认关窗。NixOS 和 Home Manager 两个模块独立求值指向同一软件包。尚未变更本机系统或用户配置。
- [Linux CI](https://github.com/purilin/waytok/actions/runs/53146006263) 在锁修复后通过。[Nix CI](https://github.com/purilin/waytok/actions/runs/53145670941) 在前一打包提交通过。本机以含锁修复的代码完成 `nix build`，产物在 `result/bin`。实测两个 CLI 进程互斥，运行期间只读检测可用，SIGUSR2 成功中止命令。
- 在独立 Sway 与临时 XDG 目录中实际启动打包的 Tauri/WebKitGTK 窗口。启动等待时发送 SIGUSR2，状态变为「已停止」，窗口保留。拖动框选 110×90 模板，保存文件权限为 0600，试检测命中 (92,72)，显示第 1 步标记。未保存草稿时取消关闭保留窗口，确认后退出。未在用户日常桌面发送输入。

### 尚待覆盖的环境

多物理屏幕的非矩形排列、分数缩放和不同合成器仍需实机验证。ONNX 单次推理无法即时打断。模板匹配针对小图块，过大的低对比度模板会增加检测延迟。用户需自行提供适配的模型。

## 2027-01-01 · MD3 动态 UI、预览视图、多尺度检测与步骤块工作流

### 问题定位与设计决策

- **实机日志与分数缩放排障**：排查本机运行环境发现，用户桌面为 Umbriel 1.1.0（`DP-3` 物理 `2560×1440`，分数缩放 `1.6×`，逻辑 `1600×900`），且运行 XWayland 游戏/应用（VRChat，`direct scanout`）。原有模板匹配要求 1:1 尺寸且 100% 像素满足逐通道容差，既不支持超画幅原图/分数缩放比例，也对半透明叠加、抗锯齿或透明边距零容错，导致即使将容差拉满至 80 仍无法命中原图。
- **检测引擎重构（`core/src/vision.rs`、`core/src/model.rs`）**：
  - 为 `Color`、`Template`、`Yolo` 增加可选检测区域 `region: Option<Region>`（ROI 越界自动裁剪并还原全屏坐标）；`Hit` 增加可选 `bbox: Option<Region>`；新增 `DetectReport`（含 `hit`、未达阈值时的最高候选 `best`、全部候选 `hits`、耗时 `elapsed_ms` 与可读诊断 `note`）。
  - `Trigger::Template` 新增 `threshold`（默认 `85`，范围 `1..=100`）和 `mode`（`auto` 智能多尺度 / `fast` 快速 1:1 / `exact` 精确容差），旧版 `tasks.json` 通过 `#[serde(default)]` 无缝兼容。
  - 模板加载改用 RGBA 透明掩码（`alpha >= 128`），结合容差死区颜色相似度与亮度 ZNCC（低方差纯色块自动回退至颜色相似度，无 NaN），并引入多级金字塔粗到精搜索；`auto` 模式内置常见缩放比（显式包含 `0.625 = 1/1.6` 与 `1.6`）并在模板大于搜索画面时自动补充自适应缩放比及 ±5% 精细复检。
  - 新增 `extract_palette` 从画面中提取主色调，供前端动态取色使用。
- **统一步骤块执行引擎（`core/src/model.rs`、`core/src/runner.rs`、`core/src/bin/waytok-cli.rs`）**：
  - `Trigger` 新增默认变体 `Always`；`Action` 新增嵌套流程块 `IfDetected`（条件触发块，支持 `edge`、`then`/`otherwise`）、`WaitUntil`（等待触发块，支持 `timeout`/`interval`、`then`/`on_timeout` 兼容 `onTimeout`）与 `Repeat`（循环步骤块，递归深度上限 8 层）。
  - `Runner::execute` 启动时一次性递归预编译所有嵌套触发器的 `Detector`，按需复用单周期截帧并在键鼠/等待/命令动作后失效帧缓存，支持按步骤路径维护 `edge` 状态；`waytok-cli check` 自动选取顶层或首个嵌套触发器。
- **Tauri 预览与无损裁切扩展（`src-tauri/src/main.rs`）**：
  - 增加 `FrameCache` 状态；`inspect` 兼容原有参数并扩展 `reuse_frame`（基于缓存帧即时复检，避免调整参数时反复截屏遮挡）与 `image_path`（加载本地图片直接试检测）；新增 `crop_cached_frame` 从原始 `RgbImage` 无损裁切保存模板（保留 `save_template` 兼容）。
- **MD3 动态取色、高级动效与预览视图（`src/`）**：
  - 新增 `src/theme.js`（纯 JS OKLCH MD3 调色板引擎，无新增 npm 依赖），支持 6 组预设种子、自定义种子、明暗/跟随系统切换及从预览画面自动提取动态配色。
  - 重写 `src/style.css`，引入 MD3 Emphasized/Spring 缓动、圆角形变、列表 FLIP 重排、扫描光束、命中框锁定与雷达脉冲动画，并遵循 `prefers-reduced-motion`。
  - 新增 `src/PreviewView.vue`（实时截帧/本地图片测试/自动刷新/ROI 框选/模板裁切/选点取色/命中框与最佳候选诊断叠加/缓存帧即时复检）、`src/StepList.vue`（递归步骤块编辑器）与 `src/TriggerFields.vue`，升级 `src/App.vue`（编辑/预览/分屏三视图切换与旧任务一键转步骤块），移除旧的 `Condition.vue` 与 `Actions.vue`。

### 本轮验证记录

- `cargo fmt --check` 与 `cargo clippy --locked --all-targets -- -D warnings`（`core` 与 `src-tauri` 均零警告）。
- `cargo test --locked --manifest-path core/Cargo.toml`：23 项核心单测 + 2 项 CLI 集成测试全过（覆盖原图自检、2×/1.6×/1.5×/0.67× 多尺度、RGBA 透明掩码、半透明噪声、纯色模板、ROI 过滤与坐标还原、旧版 JSON 兼容、嵌套流程块校验与执行）。
- `cargo test --locked --manifest-path core/Cargo.toml --test onnx -- --ignored`：合成 ONNX 测试通过。
- `cargo test --locked --manifest-path src-tauri/Cargo.toml`：通过。
- `node --test src/tasks.test.js`：10 项测试全过（坐标/裁切/ROI、步骤树规范化与迁移、OKLCH WCAG AA+ 对比度与调色板提取）。
- `npm run build` 与无头 Chrome 冒烟测试 `node .github/ui-smoke.mjs`（更新覆盖模板裁切、ROI 框选与缓存帧复检、步骤块保存、运行时快照隔离、预览命中与越界偏移、动态配色切换及关窗确认）：全部通过。
- 只读运行 `waytok-cli list` 验证用户现有 `~/.config/io.github.purilin.waytok/tasks.json` 解析无误；修复切换目标会话时预览帧缓存未清空的问题。
- 本地执行 `nix build --no-link` 完整构建 Tauri 2 + `waytok-cli` Release 产物通过，未新增任何 Cargo 或 npm 外部依赖，保持 `Cargo.lock`、`package-lock.json` 与 Nix 构建锁定兼容。
