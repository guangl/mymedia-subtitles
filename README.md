# 片屿字幕校时 · MyMedia Subtitles

[![持续集成](https://github.com/guangl/mymedia-subtitles/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/guangl/mymedia-subtitles/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-2024-934729)](Cargo.toml)
[![Apache 2.0](https://img.shields.io/badge/license-Apache--2.0-2767bc)](LICENSE)
[![正式版](https://img.shields.io/github/v/release/guangl/mymedia-subtitles)](https://github.com/guangl/mymedia-subtitles/releases/latest)

校验 UTF-8 SRT 字幕，按毫秒平移时间轴，或用一段 PCM 音频估算固定延迟。可独立使用命令行、标准输入或 HTTP。[片屿](https://github.com/guangl/my-media)直接依赖[核心库](core)，无需额外部署服务或共享数据库。

[快速开始](#快速开始) · [HTTP 与标准输入](#http-与标准输入) · [OpenAPI 3.1](openapi.json) · [验证](#验证)

[完整手册](https://guangl.github.io/mymedia-subtitles/) · [容器镜像](https://github.com/guangl/mymedia-subtitles/pkgs/container/mymedia-subtitles) · [离线下载](https://github.com/guangl/mymedia-subtitles/releases/latest) · [发布与回退](https://guangl.github.io/mymedia-subtitles/#release)

[版本记录](CHANGELOG.md) · [使用帮助](SUPPORT.md) · [参与贡献](CONTRIBUTING.md) · [安全政策](SECURITY.md) · [第三方声明](THIRD_PARTY.md)

## 快速开始

使用稳定版 Rust，在仓库根目录运行 `cargo install --locked --path .`。只需 HTTP 接口时，可以直接启动 Linux AMD64 或 ARM64 容器。服务没有内置鉴权，示例仅向本机开放端口。

```sh
docker run --rm --read-only --cap-drop ALL -p 127.0.0.1:8791:8791 ghcr.io/guangl/mymedia-subtitles:v1.0.0
```

自行构建时运行 `docker build -t mymedia-subtitles .`，然后把上述命令的镜像名改为 `mymedia-subtitles`。

## 本地操作

校验 UTF-8 SRT 的时间、顺序和正文，按毫秒整体平移并返回 JSON 中的 `srt` 和 `count`。时长单位为秒，偏移默认为零。保留原文件。多行对白会合并为空格分隔的一行。

```sh
mymedia-subtitles film.srt 7200 -500
mymedia-subtitles align sample.srt sample.pcm
```

自动校时适用于从零开始、时长相同的短样本。PCM 需为 8 kHz、单声道、16 位有符号小端音频。仅估算固定延迟，证据不足时返回零，不保证已对齐。长片需分段校验。在线字幕搜索、翻译和转写队列仍由 MyMedia 管理。

## HTTP 与标准输入

执行 `mymedia-subtitles serve`，默认仅监听回环地址。服务没有身份认证，不要直接暴露到公网。[接口定义](openapi.json) 与标准输入共用相同请求结构。无参数启动时读取一份 JSON。

```sh
curl -fsS http://127.0.0.1:8791/v1/subtitles -H 'Content-Type: application/json' \
  --data '{"srt": "1\n00:00:01,000 --> 00:00:02,000\n你好", "duration": 5, "offset_ms": 500}'
```

## 验证

准备稳定版 Rust、Python 3、FFmpeg、cargo-llvm-cov 0.8.7 和带 llvm-tools-preview 的 nightly-2026-12-20。执行 `bash ci/verify.sh` 完成静态检查、覆盖率验证及本地 TCP 冒烟测试。

`bash ci/coverage.sh` 对 src 和 core/src 的行、函数、分支按原始计数要求 100%，检查 [命令行场景](tests/scenarios.txt) 和 [Rust 测试清单](tests/rust-cases.txt)。HTTP 用内存连接验证真实请求解析、错误恢复和关闭。TCP 冒烟测试另需允许绑定本地端口。

## 源码导览

[服务入口](src/main.rs)负责监听与 HTTP 路由，[操作实现](src/operation.rs)负责输入和输出，[核心库](core/src)实现媒体规则。回归用例见 [tests](tests/)。

本项目采用 [Apache License 2.0](LICENSE)，请保留[署名声明](NOTICE)。

[文档站](docs/)由 [Pages 工作流](.github/workflows/pages.yml)验证并发布。修改后运行 `python3 tests/check_site.py` 和 `node --check docs/site.js`。
