use std::env;
use std::net::IpAddr;

use km003c_lib::GraphSampleRate;

pub const RATE_HID: u8 = 0xFF;
pub const DEFAULT_PORT: u16 = 47820;
pub const DEFAULT_DISCOVERY_PORT: u16 = 47821;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeterMode {
    Auto,
    Vendor,
    Hid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Run,
    List,
    Read,
    Stat,
    Watch,
    Version,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub command: Command,
    pub bind: IpAddr,
    pub port: u16,
    pub discovery_port: u16,
    pub discovery: bool,
    pub allow_control: bool,
    pub name: String,
    pub rate: GraphSampleRate,
    pub mode: MeterMode,
    pub serial: Option<String>,
    pub push_hz: u32,
    pub verbose: bool,
}

impl Config {
    pub fn parse<I>(args: I) -> Result<Option<Self>, String>
    where
        I: IntoIterator<Item = String>,
    {
        let mut cfg = Config::default();
        let mut it = args.into_iter().peekable();
        if let Some(arg) = it.peek().filter(|arg| !arg.starts_with('-')) {
            cfg.command = match arg.as_str() {
                "run" | "server" => Command::Run,
                "ls" => Command::List,
                "read" => Command::Read,
                "stat" => Command::Stat,
                "watch" => Command::Watch,
                "help" => return Ok(None),
                other => return Err(format!("未知命令：{other}")),
            };
            it.next();
        }
        while let Some(arg) = it.next() {
            let flag = arg.as_str();
            let allowed = match flag {
                "-h" | "--help" | "-V" | "--version" | "-v" | "--verbose" => true,
                "-b" | "--bind" | "-p" | "--port" => {
                    matches!(cfg.command, Command::Run | Command::Stat | Command::Watch)
                }
                "-i" | "--serial" => {
                    matches!(cfg.command, Command::Run | Command::Read | Command::List)
                }
                _ => cfg.command == Command::Run,
            };
            if !allowed {
                return Err(format!("当前命令不支持参数 {flag}"));
            }
            match flag {
                "-h" | "--help" => return Ok(None),
                "-V" | "--version" => cfg.command = Command::Version,
                "-b" | "--bind" => {
                    cfg.bind = parse_value(&mut it, "--bind")?
                        .parse()
                        .map_err(|_| "地址格式不对，例如 0.0.0.0".to_string())?
                }
                "-p" | "--port" => {
                    cfg.port = parse_value(&mut it, "--port")?
                        .parse()
                        .map_err(|_| "端口必须是 1-65535".to_string())?
                }
                "-d" | "--discovery-port" => {
                    cfg.discovery_port = parse_value(&mut it, "--discovery-port")?
                        .parse()
                        .map_err(|_| "发现端口必须是 1-65535".to_string())?
                }
                "-n" | "--name" => cfg.name = parse_value(&mut it, "--name")?,
                "-s" | "--sps" => cfg.rate = parse_rate(&parse_value(&mut it, "--sps")?)?,
                "-m" | "--mode" => cfg.mode = parse_mode(&parse_value(&mut it, "--mode")?)?,
                "-i" | "--serial" => cfg.serial = Some(parse_value(&mut it, "--serial")?),
                "-f" | "--push-hz" => {
                    cfg.push_hz = parse_value(&mut it, "--push-hz")?
                        .parse()
                        .map_err(|_| "推送频率必须是 1-240".to_string())?
                }
                "--server" => {}
                "-r" | "--read-only" => cfg.allow_control = false,
                "-D" | "--no-discovery" => cfg.discovery = false,
                "-v" | "--verbose" => cfg.verbose = true,
                other => return Err(format!("不认识的参数：{other}")),
            }
        }
        if cfg.port == 0 || cfg.discovery_port == 0 {
            return Err("端口不能为 0".to_string());
        }
        if cfg.push_hz == 0 || cfg.push_hz > 240 {
            return Err("推送频率必须在 1-240 Hz".to_string());
        }
        if cfg.name.len() > 60 {
            cfg.name = cfg.name.chars().take(60).collect();
        }
        Ok(Some(cfg))
    }

    pub fn rate_code(&self) -> u8 {
        rate_code(self.rate)
    }
}

impl Default for Config {
    fn default() -> Self {
        let name = env::var("COMPUTERNAME")
            .or_else(|_| env::var("HOSTNAME"))
            .unwrap_or_else(|_| "PowerZ Link".to_string());
        Config {
            command: Command::Run,
            bind: IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED),
            port: DEFAULT_PORT,
            discovery_port: DEFAULT_DISCOVERY_PORT,
            discovery: true,
            allow_control: true,
            name,
            rate: GraphSampleRate::Sps50,
            mode: MeterMode::Auto,
            serial: None,
            push_hz: 60,
            verbose: false,
        }
    }
}

fn parse_value<I>(it: &mut I, flag: &str) -> Result<String, String>
where
    I: Iterator<Item = String>,
{
    it.next().ok_or_else(|| format!("{flag} 后面缺少值"))
}

fn parse_rate(value: &str) -> Result<GraphSampleRate, String> {
    match value {
        "2" => Ok(GraphSampleRate::Sps2),
        "10" => Ok(GraphSampleRate::Sps10),
        "50" => Ok(GraphSampleRate::Sps50),
        "1000" => Ok(GraphSampleRate::Sps1000),
        _ => Err("采样率只能是 2、10、50 或 1000".to_string()),
    }
}

fn parse_mode(value: &str) -> Result<MeterMode, String> {
    match value {
        "auto" => Ok(MeterMode::Auto),
        "vendor" => Ok(MeterMode::Vendor),
        "hid" => Ok(MeterMode::Hid),
        _ => Err("仪表模式只能是 auto、vendor 或 hid".to_string()),
    }
}

pub fn rate_code(rate: GraphSampleRate) -> u8 {
    rate as u8
}

pub fn rate_from_code(code: u8) -> Option<GraphSampleRate> {
    match code {
        0 => Some(GraphSampleRate::Sps2),
        1 => Some(GraphSampleRate::Sps10),
        2 => Some(GraphSampleRate::Sps50),
        3 => Some(GraphSampleRate::Sps1000),
        _ => None,
    }
}

pub fn rate_hz(code: u8) -> u32 {
    match code {
        0 => 2,
        1 => 10,
        2 => 50,
        3 => 1000,
        _ => 0,
    }
}

pub fn usage() -> String {
    let mode = if cfg!(feature = "gui") {
        "  powerz-link               打开桌面界面\n  powerz-link <文件.pzl>    回放测量记录"
    } else {
        "  powerz-link               启动无界面服务"
    };
    format!("PowerZ Link

用法: powerz-link [命令] [选项]

{mode}
  run    启动无界面服务，也可用 server 或 --server
  ls     列出 KM003C 和 USB 序列号
  read   通过 HID 读一次，可用 -i 指定仪表
  stat   查看运行状态，默认连接本机
  watch  监看实时读数，Ctrl+C 退出

  -b, --bind <IP>             监听地址，stat/watch 时为目标地址
  -p, --port <端口>           TCP，默认 47820
  -d, --discovery-port <端口> UDP，默认 47821
  -D, --no-discovery          关闭发现
  -r, --read-only             只读，禁止远程调压和修改采样率
  -n, --name <名称>           局域网名称
  -i, --serial <序列号>       指定 KM003C
  -m, --mode <auto|vendor|hid> USB 模式，默认 auto
  -s, --sps <2|10|50|1000>    采样率，默认 50
  -f, --push-hz <1-240>       推送频率，默认 60
  -v, --verbose               调试日志
  -V, --version               版本
  -h, --help                  帮助

服务默认监听所有网络接口并允许远程控制。仅在可信网络使用。\n仅本机访问: powerz-link run -b 127.0.0.1 -D\nWindows 高速采样需为接口 0 安装 WinUSB。HID 使用系统驱动。")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Option<Config>, String> {
        Config::parse(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn short_options_match_long_options() {
        let short = parse(&[
            "run",
            "-b",
            "127.0.0.1",
            "-p",
            "48001",
            "-d",
            "48002",
            "-n",
            "foo",
            "-i",
            "012",
            "-m",
            "vendor",
            "-s",
            "1000",
            "-f",
            "23",
            "-D",
            "-v",
        ])
        .unwrap()
        .unwrap();
        let long = parse(&[
            "--bind",
            "127.0.0.1",
            "--port",
            "48001",
            "--discovery-port",
            "48002",
            "--name",
            "foo",
            "--serial",
            "012",
            "--mode",
            "vendor",
            "--sps",
            "1000",
            "--push-hz",
            "23",
            "--no-discovery",
            "--verbose",
        ])
        .unwrap()
        .unwrap();
        assert_eq!(short, long);
        assert_eq!(short.command, Command::Run);
        assert_eq!(short.rate_code(), 3);
        assert!(short.allow_control);
        for args in [["run", "-r"], ["server", "--read-only"], ["--server", "-r"]] {
            assert!(!parse(&args).unwrap().unwrap().allow_control);
        }
    }

    #[test]
    fn parses_commands_and_rejects_invalid_options() {
        for (arg, expected) in [
            ("run", Command::Run),
            ("server", Command::Run),
            ("--server", Command::Run),
            ("stat", Command::Stat),
            ("watch", Command::Watch),
            ("ls", Command::List),
            ("read", Command::Read),
            ("-V", Command::Version),
        ] {
            assert_eq!(parse(&[arg]).unwrap().unwrap().command, expected);
        }
        assert!(parse(&["help"]).unwrap().is_none());
        for args in [
            &["ls", "stat"][..],
            &["read", "-r"],
            &["read", "-s", "50"],
            &["stat", "-i", "3"],
            &["ls", "-b", "127.0.0.1"],
            &["-s", "500"],
            &["-p", "0"],
            &["-f", "241"],
            &["-b"],
            &["-m", "usb"],
            &["invalid"],
        ] {
            assert!(parse(args).is_err());
        }
    }
}
