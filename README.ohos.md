# OH-Hatoba

Hatoba 的 HarmonyOS 社区移植版，适用于 ARM64 **鸿蒙电脑（2in1）和鸿蒙平板**，最低声明为 HarmonyOS 6 / API20。
应用名称和图标沿用上游 Hatoba。

| 版本 | 适用范围 | 入口 |
| --- | --- | --- |
| [v0.9.2](https://github.com/scarletkc/Hatoba/releases/tag/v0.9.2) 开发分支 | 包含 SFTP 批量保存、代码片段和长日志导出，可从源码构建 | [构建](#构建) · [两台设备的升级记录](platform/harmonyos/docs/validation.md#candidate-092) |
| v0.9.0 公开预发布版 | 提供未签名 HAP，含 HUKS 生物识别解锁，批量下载仍需逐个确认 | [下载与安装](#download-090) |

<a id="download-090"></a>

## 下载与安装 · 已发布的 v0.9.0

[下载 v0.9.0 预发布版](https://github.com/TennousuAthena/OH-Hatoba/releases/tag/ohos-v0.9.0) · [构建记录](platform/harmonyos/docs/evidence/2026-12-19-release-090-export.json) · [平板实测](platform/harmonyos/docs/validation.md#matepad-huks-090) · [电脑实测](platform/harmonyos/docs/validation.md#huks-090)

本版只提供 **未签名 release HAP**（`moe.kiwi.ohhatoba`，版本码 `90000`）。
下载后先核对 SHA-256，再用匹配包名和目标设备的证书与 Profile 自行签名安装。
本版不含鸿蒙电脑本地安装 APP，支持范围为鸿蒙电脑和平板。

```text
a0391a0c297ae1711dcdaad5cc1e948743cad5fda1cc8e23d82f736bc8494d8b  Hatoba_0.9.0_harmonyos-arm64-release-unsigned.hap
```

## 当前进度

默认入口已经是完整的 Hatoba React 应用。鸿蒙宿主编译同一份 Rust 业务源文件，
通过生成的分发器接入 222 个处理函数。前端与上游共用包含 260 条命令的接口。

- SSH、Telnet、命令历史与建议、PTY、SFTP、三类端口转发、保险库、同步/Worker 部署、远程 AI、Skills、HTTP MCP 和 OAuth
  使用上游实现，没有建立鸿蒙业务副本。
- v0.9.2 支持代码片段、实验性的 AI 消息建议和终端文本导出。导出支持 `.txt` 和 `.log`，长文本分块写入。
  可以创建、编辑和同步串口主机配置。鸿蒙端暂不支持扫描或打开物理串口。
- ArkTS 提供系统文件选择、剪贴板粘贴按钮、外部浏览器、通知、生命周期与后台传输申请。
  文件通过用户授权的描述符和不透明句柄访问，Web 不能指定应用私有路径。
- TLS 使用鸿蒙 Certificate Manager 的系统 CA；设备密钥使用 Asset Store，其他原生密文采用
  上游 AEAD。生物识别解锁使用 HUKS 保护本机副本，认证令牌和保险库密钥均不经过 Web。
- 终端保持二进制帧，按 xterm 消费完成确认额度；触屏设备提供辅助按键，软键盘使用内容缩放避让。

## 真机验证

[MateBook Pro](platform/harmonyos/docs/evidence/2026-12-20-2in1-092-e2e.json) 和
[MatePad Pro](platform/harmonyos/docs/evidence/2026-12-20-tablet-092-e2e.json)
均从 v0.9.0 覆盖升级到同一份 v0.9.2 构建，各通过两轮端到端测试和普通启动验证。
两轮均覆盖 SSH、Telnet、SFTP 传输与取消、三类端口转发、代码片段和长日志导出。
平板另测了触控、软键盘唤起与收起，以及切回应用后的选项保留。

开发分支的[构建目标](platform/harmonyos/upstream.candidate.json)为 v0.9.2。
[升级审计](platform/harmonyos/docs/evidence/2026-12-20-upstream-092-audit.json)保留了
5 项桌面 Rust 回归失败，在同一台主机上用上游 v0.9.2 原版也能复现。
[已验证基线](platform/harmonyos/upstream.json)暂未推进。

## 使用限制

本版不提供本地终端、stdio MCP、桌面 SSH Agent/CLI、外部程序编辑器、托盘和桌面自动更新。
来自其他设备的这些配置会保留；本机能力控制执行和界面入口。
后台申请由系统决定，不能保证应用被回收后继续保持 SSH 连接。
同步与 AI 默认直连；可在设置中选择已保存的 HTTP/SOCKS5 代理。鸿蒙当前不自动读取系统代理，
界面会按本机能力显示这一区别。

API20 基线设备、中文输入法、其他文件提供方和系统恢复仍需完成人工验收。

## SFTP 批量下载

v0.9.2 开发分支在鸿蒙平板和鸿蒙电脑上使用系统批量保存窗口。选中多个远端文件后，
按回车或选择「下载」，每批最多 500 个文件只需确认一次保存位置。取消本批后，
后续批次也会停止，之前已经排队的下载继续执行。单个文件仍可单独指定保存名称。

系统可能在确认保存时预建空文件。传输失败或中途取消后，请检查目标文件是否完整。
如果系统重命名后无法确定文件对应关系，应用会停止本批写入。可换到空目录后重试。

[MatePad Pro 的系统保存窗口测试](platform/harmonyos/docs/validation.md#sftp-batch-picker)在此前的独立测试构建上完成。
两份文件共用一次确认，取消时没有创建下载任务。电脑上的系统保存窗口仍待实测。

## 使用生物识别解锁

先在系统中录入指纹或人脸。用主密码打开保险库，在「设置 → 安全 → 解锁」中开启
「使用生物识别解锁」，输入主密码确认并完成系统认证。设备需提供 HUKS 身份认证访问控制
和至少一种可用的 ATL2 生物识别方式。开关只对本机生效，电脑和平板需分别开通。

旧版用 Asset 保存的生物识别副本需重新绑定。首次绑定时会验证 HUKS 是否能解开当前保险库的
本机副本，验证成功并保存后再清理旧副本。主密码、恢复码、跨端同步格式和已有保险库条目保持不变。
若新增指纹或人脸使对应授权失效，可使用主密码解锁后重新绑定。请妥善保管主密码和恢复码。

[MateBook Pro](platform/harmonyos/docs/validation.md#huks-090) 和
[MatePad Pro](platform/harmonyos/docs/validation.md#matepad-huks-090) 均已用隔离测试包验证指纹开通、
重启应用后解锁、关闭绑定和主密码解锁。平板还验证了共享设置开关和锁定页。
普通版绑定、旧版凭据迁移和人脸认证仍待实测。

## 构建

需要上游要求的 Rust、Node.js、pnpm，以及 DevEco Studio 和 API26 SDK。安装 OHOS Rust 标准库：

```sh
pnpm install --frozen-lockfile
rustup target add aarch64-unknown-linux-ohos
pnpm ohos:build
```

默认使用 macOS `/Applications/DevEco-Studio.app/Contents`，其他安装位置设置
`HATOBA_DEVECO_HOME`；独立 Native SDK 可设置 `HATOBA_OHOS_NDK`。脚本明确使用当前安装 SDK，
不下载或升级 SDK。`pnpm ohos:build` 默认采用 debug 模式，有本地签名配置时自动签名；
没有本地签名配置时输出未签名开发 HAP：
`platform/harmonyos/entry/build/default/outputs/default/entry-default-unsigned.hap`。

真机调试使用当前包名 `moe.kiwi.ohhatoba` 的专用 profile。在 DevEco 生成调试签名后执行
`node scripts/harmonyos/local-signing.mjs capture`，把自动写入的凭据迁到忽略的本地配置；
Hvigor只在内存中载入该配置，后续构建无需把凭据写回受版本控制的文件。
存在本地配置时，构建同时生成并检查 `entry-default-signed.hap`，签名未生效时直接失败。
签名配置不适用于其他开发者或未纳入该 profile 的设备，需要各自生成。

导出未签名的 release HAP：

```sh
scripts/harmonyos/build-hap.sh --release --unsigned
```

`--release` 同时选择 Rust 的 release profile、CMake 的 Release 模式和 Hvigor/ArkTS 的
release 构建。`--unsigned` 在内存中清除签名配置关联，并跳过读取本地签名材料，保留本地配置文件。
输出仍为上述 `entry-default-unsigned.hap`；每次构建都会清理旧的签名与未签名产物，再检查本轮输出。
未签名 HAP 不能直接安装，需要自行使用匹配 `moe.kiwi.ohhatoba` 且适用于目标设备的证书和
Profile 签名。鸿蒙版本使用独立标签 `ohos-v<版本号>`。release 编译会把 Rust 源码路径映射为
`/cargo` 和 `/hatoba`，构建结束时检查原生库中是否仍有本机路径。

安装签名包后可重复运行真机检查（仅重启此应用）：

```sh
python3 scripts/harmonyos/check-device.py --target <hdc-target>
python3 scripts/harmonyos/check-device.py --target <hdc-target> --app
```

release 应用受设备 hilog 级别过滤；若设备只记录 W 以上日志，需临时执行
`hdc -t <hdc-target> shell hilog -b I -T OH-Hatoba` 后再验证，并在测试结束后恢复原有效日志级别。
仅调整应用 tag，不需要改变全局日志级别。

首次验证可加 `--install-hap <signed.hap>`：先核对包结构再安装，并在成功证据中记录
本次实际安装文件的 SHA-256，避免把另一次重建的摘要误记为设备上的产物。

默认检查核对 OHOS ARM64、上游提交、五项依赖结果，以及通过真实 typed facade 运行的保险库和主机 CRUD。
`--app` 检查普通入口的原生初始化、能力读取、保险库状态和 React 渲染，不操作用户保险库。
`--network` 额外要求下面的生成数据服务；先在本机分别运行，再通过 hdc 临时反向映射端口：

```sh
cargo run -p hatoba-ohos --features test-tools --bin fixture-server --locked
python3 scripts/harmonyos/fixture-http.py
python3 scripts/harmonyos/fixture-tls.py
python3 scripts/harmonyos/fixture-telnet.py
# 对每个测试设备分别执行；不影响其他端口映射。
hdc -t <hdc-target> rport tcp:22222 tcp:22222
hdc -t <hdc-target> rport tcp:28080 tcp:28080
hdc -t <hdc-target> rport tcp:28443 tcp:28443
hdc -t <hdc-target> rport tcp:22323 tcp:22323
python3 scripts/harmonyos/check-device.py --target <hdc-target> --network
```

SSH 服务只回显生成数据、使用内存 SFTP，并将转发限定在固定测试目标；不执行主机 shell 或读取主机文件。
HTTP 服务不使用真实账号。TLS 负向服务使用临时自签名证书，不安装信任根。
这些服务与 `test-tools` 二进制不打入 HAP，生产业务没有测试服务回退。
Telnet 服务只协商协议并回显生成字节，不执行命令。两台设备应顺序测试，结束后删除
这四个临时反向映射并关闭服务。
检查不代替触控、IME、真实选择器或生物识别验收。

仅运行本机依赖探针：

```sh
cargo run -p hatoba-ohos --bin probe --locked
```

## 保持上游可升级

采用共享命令 facade、可注入 transport 和独立原生宿主。UI、加密和协议不建立鸿蒙副本。
升级前运行只读审计：

```sh
git fetch upstream --tags
pnpm ohos:audit -- upstream/main
```

审计列出新增/删除/变化的命令、参数、事件、DTO，以及需要复核的运行层和依赖文件。
它不会自动合并或声称变更兼容。完整流程见 [上游升级规程](platform/harmonyos/docs/upstream-updates.md)。

新增代码沿用 MIT。其他本地移植项目仅作架构与验证经验参考，未复制其桥接代码。
