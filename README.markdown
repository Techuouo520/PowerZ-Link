中文 | [English](docs/en/README.md)

# PowerZ Link

POWER-Z KM003C 的非官方桌面端和 Android 客户端。

支持电脑和手机 USB 直连，也可以通过局域网远程查看，带实时曲线、PD 报文解析、PPS 调压、E-Marker 读取和记录回放。

| 组件 | 说明 |
|---|---|
| [桌面端](Desktop/) | 多表监测、曲线分析、PD 报文、PPS / E-Marker、`.pzl` 记录与 CSV 导出 |
| [命令行](Desktop/src/cli.rs) | 列出设备、单次读取、无界面服务、远程监看（与桌面端共用 exe） |
| [Android](Client/) | USB 直连与局域网监测、曲线、PD 报文与调压 |

![PowerZ Link](docs/assets/preview.png)

## 下载

预编译版本：

https://github.com/Techuouo520/PowerZ-Link/releases

Windows 下桌面端、命令行和服务端都在同一个 `powerz-link.exe` 里；Android 直接装 APK。

## 使用

用数据线把仪表的 **HID 口**接到电脑或手机（手机直连需 Android 12+ 且支持 OTG）。

Windows 直接运行 `powerz-link.exe` 打开界面。高速采样（Vendor）和读取 E-Marker 需要接口 0 用 WinUSB 驱动，没装的话会自动回退到 HID。

需要手机远程查看时，在桌面端设置里打开局域网共享，或用命令行起服务；手机端支持自动发现，搜不到就手动填 IP 和端口。桌面共享默认只读，局域网协议不加密，只在内网使用。

### 命令行

列出已连接仪表 / HID 读一次：

```powershell
.\powerz-link.exe ls
.\powerz-link.exe read
```

启动无界面服务（`-r` 只读，禁止远程调压和改采样率）：

```powershell
.\powerz-link.exe run -r -s 50
```

查看状态 / 持续监看：

```powershell
.\powerz-link.exe stat
.\powerz-link.exe watch -b 192.168.1.10 -p 47820
```

回放 `.pzl` 记录：

```powershell
.\powerz-link.exe session.pzl
```

常用参数（完整列表见 `--help`）：

| 参数 | 说明 |
|---|---|
| `-i`, `--serial` | 按序列号选表 |
| `-m`, `--mode` | USB 模式：`auto`、`vendor`、`hid`（默认 `auto`） |
| `-s`, `--sps` | Vendor 采样率：`2`、`10`、`50`、`1000`（默认 `50`） |
| `-b`, `--bind` | `run` 监听地址，或 `stat` / `watch` 目标地址 |
| `-p`, `--port` | TCP 端口，默认 `47820` |
| `-d`, `--discovery-port` | UDP 发现端口，默认 `47821`（`-D` 关闭） |
| `-r`, `--read-only` | 只读模式，禁止远程控制 |

## 编译

```bash
git clone https://github.com/Techuouo520/PowerZ-Link.git
cd PowerZ-Link
```

桌面端与服务端（Rust 1.97+，Windows 需 MSVC 工具链）：

```bash
cargo build --release --locked --manifest-path Desktop/Cargo.toml
cargo test --locked --manifest-path Desktop/Cargo.toml
```

无界面服务端：

```bash
cargo build --release --locked --no-default-features --manifest-path Desktop/Cargo.toml --target-dir Desktop/target/headless
```

Android（JDK 17、Android SDK 37）：

```powershell
cd Client
.\gradlew.bat :app:assembleDebug :app:testDebugUnitTest
```

## 参与贡献

Issue 与 PR 的提交要求请见[贡献指南](CONTRIBUTING.md)。

## 鸣谢

- [km003c-lib](https://github.com/okhsunrog/km003c-rs)：KM003C 通信与 PD 解析
- [egui](https://github.com/emilk/egui) / [wgpu](https://github.com/gfx-rs/wgpu)：桌面端界面
- Jetpack Compose / Miuix：Android 界面

## 许可证

GNU General Public License v3.0。

详情见 [LICENSE](LICENSE)。
