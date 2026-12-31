中文 | [English](docs/en/CONTRIBUTING.md)

# PowerZ Link 贡献指南

## 提交 Issue

Issue 请尽量包含：

- PowerZ Link 版本或 commit、操作系统、仪表固件版本。
- 连接方式（USB 直连 / 桌面共享 / `powerz-link run`）与采样率设置。
- 复现步骤或命令、预期结果、实际结果和完整报错。
- 涉及 PD / PPS 问题时，附上电源档位、请求值和相关 PD 报文（如有）。

提交截图、日志或记录文件前，请先去掉序列号、内网 IP、主机名等敏感信息。

## 提交 Pull Request

每个 PR 尽量只做一件事，简要说明现象、原因和验证方式（实表、模拟数据或回放记录）。

桌面端和无界面服务共用 [Desktop/Cargo.toml](Desktop/Cargo.toml)。改动通信协议时，需要同步更新 [Desktop/src/protocol.rs](Desktop/src/protocol.rs) 和 [Protocol.kt](Client/app/src/main/java/com/powerz/link/data/Protocol.kt)，并确认两端编解码一致。

提交前跑一下对应测试：

```bash
cargo fmt --manifest-path Desktop/Cargo.toml --check
cargo clippy --locked --manifest-path Desktop/Cargo.toml --all-targets -- -D warnings
cargo test --locked --manifest-path Desktop/Cargo.toml
cargo test --locked --manifest-path Desktop/Cargo.toml --no-default-features
```

```powershell
cd Client
.\gradlew.bat :app:testDebugUnitTest :app:assembleDebug
```

保持改动小而清晰，不要提交签名密钥、本地 SDK 配置、构建产物或个人采集文件。
