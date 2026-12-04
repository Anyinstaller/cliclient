# cliclient

`cliclient` 是运行在终端里的 Anyinstaller AIP v1 安装客户端。它由 stub 启动，通过命名管道与 backend 通信，不创建图形界面。

## 功能

- 首次运行选择 `简体中文` 或 `English`
- 在终端设置安装位置
- 设置是否创建开始菜单文件夹
- 设置是否创建桌面快捷方式
- 查询安装/升级/重装/降级状态
- 实时显示安装阶段和百分比
- 失败时显示 backend 返回的错误
- 支持完全无人值守安装
- 未签名 AIP 包由 stub 直接启动，不额外弹提示

## 构建

要求 Windows 10/11 x64 与 Rust 1.95+。

```powershell
cargo build --release
```

产物：

```text
target\release\cliclient.exe
```

## AIP 启动方式

stub 按 AIP 规范启动：

```text
cliclient.exe --aip-pipe-name aip-<session-id>-client
```

`cliclient` 从当前工作目录读取 `config.toml`。额外的未知参数按 AIP 要求忽略。

## 交互模式

直接启动时默认进入交互模式：

1. 选择界面语言
2. 输入安装位置
3. 选择是否创建开始菜单文件夹
4. 选择是否创建桌面快捷方式
5. 确认安装
6. 查看实时进度和结果
7. 按回车结束

关闭“创建开始菜单文件夹”时，开始菜单快捷方式会直接创建在 Programs 根目录，不会创建同名应用文件夹。

## 无人值守模式

```powershell
cliclient.exe `
  --aip-pipe-name aip-0123456789abcdef0123456789abcdef-client `
  --silent `
  --language zh-CN `
  --install-location 'D:\Apps\Demo' `
  --no-start-menu-folder `
  --desktop-shortcut true `
  --no-pause `
  --no-color
```

参数：

| 参数 | 说明 |
| --- | --- |
| `--language <zh-CN/en-US>` | 界面语言 |
| `--install-location <PATH>` | 覆盖 `defaults.installLocation` |
| `--start-menu-folder <BOOL>` | 是否创建开始菜单文件夹 |
| `--no-start-menu-folder` | 等价于 `--start-menu-folder false` |
| `--desktop-shortcut <BOOL>` | 是否创建桌面快捷方式 |
| `--no-desktop-shortcut` | 等价于 `--desktop-shortcut false` |
| `--silent`, `--yes`, `-y` | 无人值守，不读取 stdin |
| `--no-pause` | 结束后不等待回车 |
| `--no-color` | 禁用 ANSI 颜色 |
| `--help`, `-h` | 显示帮助 |
| `--version`, `-V` | 显示版本 |

## 退出码

| 退出码 | 含义 |
| --- | --- |
| `0` | 安装成功，或用户主动取消 |
| `1` | backend 报告安装失败，或版本策略禁止操作 |
| `2` | 配置、管道连接或协议错误 |

## 模块

| 文件 | 职责 |
| --- | --- |
| `src/args.rs` | 参数解析与管道名校验 |
| `src/config.rs` | 读取和校验 AIP `config.toml` |
| `src/frame.rs` | AIP 帧编码、解码与缓冲限制 |
| `src/messages.rs` | AIP 消息构造和解析 |
| `src/pipe.rs` | 带超时和安全 QoS 的命名管道客户端 |
| `src/session.rs` | 安装会话状态机 |
| `src/ui.rs` | 双语终端 UI、提示和进度显示 |

## 测试

```powershell
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
```

集成测试会创建真实 Windows 命名管道，启动 `cliclient.exe`，验证完整 AIP 握手、进度消息、完成消息和 `readyToExit`。

## License

MPL-2.0
