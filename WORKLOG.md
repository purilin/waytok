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
