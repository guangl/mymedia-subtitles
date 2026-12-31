# 片屿字幕校时 · MyMedia Subtitles

[![持续集成](https://github.com/guangl/mymedia-subtitles/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/guangl/mymedia-subtitles/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-2024-934729)](Cargo.toml)
[![Apache 2.0](https://img.shields.io/badge/license-Apache--2.0-2767bc)](LICENSE)
[![正式版](https://img.shields.io/github/v/release/guangl/mymedia-subtitles)](https://github.com/guangl/mymedia-subtitles/releases/latest)

按影片指纹查找公开字幕，校验 UTF-8 SRT 字幕并平移时间轴，也能用一段 PCM 音频估算固定延迟。可独立使用命令行、标准输入或 ConnectRPC。[片屿](https://github.com/guangl/my-media)使用[核心库](core)完成本地计算。所有来源请求通过字幕服务执行。`Material` 查询档案、镜像与私密字幕时，双方须配置相同的 `MYMEDIA_SUBTITLES_TOKEN`（至少 16 个字符）。将片屿的 `MYMEDIA_SUBTITLES_URL` 设置为字幕服务根地址，私密库仍在本地渲染。

[快速开始](#快速开始) · [ConnectRPC 与标准输入](#connectrpc-与标准输入) · [Protobuf 定义](src/rpc.proto) · [验证](#验证)

[完整手册](https://guangl.github.io/mymedia-subtitles/) · [容器镜像](https://github.com/guangl/mymedia-subtitles/pkgs/container/mymedia-subtitles) · [离线下载](https://github.com/guangl/mymedia-subtitles/releases/latest) · [发布与回退](https://guangl.github.io/mymedia-subtitles/#release)

[版本记录](CHANGELOG.md) · [使用帮助](SUPPORT.md) · [参与贡献](CONTRIBUTING.md) · [安全政策](SECURITY.md) · [第三方声明](THIRD_PARTY.md)

[时间轴复核](core/src/timing/review/mod.rs)负责候选验收、原声抽样和转写结果比对。宿主提供音频和本地工具。

[分段转写](core/src/transcription.rs)对本地 Whisper 输出单独校验。最后一句在片段内开始、结束时间最多超出 5 秒时，将其裁到音频末尾。整句落在末尾之外或超出更多时，拒绝该片段。外部 SRT 仍使用原有校验规则。

## 快速开始

使用稳定版 Rust，在仓库根目录运行 `cargo install --locked --path .`。独立部署时，请使用包含本次协议更新的代码构建服务镜像。基本查询和渲染无需鉴权，示例仅向本机开放端口。

```sh
docker build -t mymedia-subtitles:local .
docker run --rm --read-only --cap-drop ALL -p 127.0.0.1:8791:8791 mymedia-subtitles:local
```

片屿和服务需要使用同一版协议。旧版 v1.0.0 镜像仅支持原来的 REST 接口。

## 本地操作

校验 UTF-8 SRT 的时间、顺序和正文，按毫秒整体平移并返回 JSON 中的 `srt` 和 `count`。时长单位为秒，偏移默认为零。保留原文件。多行对白会合并为空格分隔的一行。

```sh
mymedia-subtitles film.srt 7200 -500
mymedia-subtitles align sample.srt sample.pcm
```

自动校时适用于从零开始、时长相同的短样本。PCM 需为 8 kHz、单声道、16 位有符号小端音频。仅估算固定延迟，证据不足时返回零，不保证已对齐。长片需分段校验。片屿在本地读取文件和计算指纹，管理字幕任务、翻译和转写队列。

[字幕规则](core/src/captions)负责字幕分类、语言转换、外挂与内封字幕排序、画面复核采样和译文校验。宿主负责授权、读取本地文件、运行抽帧和文字识别工具以及保存结果。

[来源适配](core/src/providers)由 `subtitle-core` 的 `sources` 功能提供。它负责 OpenSubtitles、射手、Archive、字幕镜像和可选 SubtitleCat 的检索请求、下载限制与响应校验。字幕服务通过 `Lookup` 处理公开库指纹查找，通过 `Material` 查询 Archive、字幕镜像和私密来源。片屿主服务处理本地收件箱、缓存与用户授权。私密库仅在显式开启 SubtitleCat 并满足原有授权条件时按番号查询。远程 Render 接口不接收检索密钥或文件路径，也不能指定下载地址。

数据库读写和采集状态轮询都由片屿主服务负责。公开库的指纹查找未能选出目标字幕时，主服务才会为 Archive 检索提供已经核实的片名、年份和集号。每次读取都会重新核对任务租约、文件版本和媒体库权限，检索和下载期间不占用数据库连接。

## ConnectRPC 与标准输入

执行 `mymedia-subtitles serve`，默认仅监听回环地址。基本查询和渲染无需身份认证，不要直接暴露到公网。校时时，片屿调用一次 [Render](src/rpc.proto)，发送对白、起止毫秒、视频时长和偏移，收到校时后的 SRT 和条数。主服务复核后写入文件，不向子服务发送路径、音频或视频。远程失败时保留原件。

公开库可以通过一次 [Lookup](src/rpc.proto) 同时提交 OpenSubtitles 的 16 位十六进制指纹、文件字节数和射手的四段摘要，也可以只提供其中一种指纹。请求还包括目标语言、是否接受外语字幕、视频时长。服务从本机环境变量 `MYMEDIA_OPENSUBTITLES_API_KEY` 读取密钥。未配置密钥时跳过该来源，射手仍可用。运行容器时可通过 `-e MYMEDIA_OPENSUBTITLES_API_KEY` 传入已导出的变量。独立运行时请安装 FFmpeg，容器已包含它。

字幕服务只返回原始候选。需要翻译时设置 `allowForeign: true`，由调用方核对时间轴并决定翻译哪条字幕。片屿主服务读取 `MYMEDIA_TRANSLATION_URL`、`MYMEDIA_TRANSLATION_TOKEN` 和 `MYMEDIA_TRANSLATION_RETRIES`，只发送已选中的对白与上下文。字幕服务无需翻译凭据。

旧请求的非空 `destination`、`translate: true` 或指定的 `retries` 会返回参数错误。请先升级主服务，再更新字幕服务。需要导出时，在主服务设置 `MYMEDIA_SUBTITLES_EXPORT=1` 和 `MYMEDIA_SUBTITLES_OUTPUT_DIR`，挂载已有可写绝对目录。要同时导出选中并翻译的外语候选，在主服务启用 `MYMEDIA_SUBTITLES_TRANSLATE=1`。[回环测试](tests/download.py)检查外语候选、旧请求拒绝和无文件写入。

两个来源共用 24 秒预算。OpenSubtitles 选出首条合格字幕后停止消耗下载额度，射手按语言、时间轴和对白筛选。合并后最多返回三条候选，每条包含来源、语言、是否匹配和完整 SRT，片屿再根据本地音频复核。私密库不调用 Lookup 或 Render。

服务接受二进制 Protobuf 和 [Connect JSON](openapi.json)。请求提供完整 `srt` 或结构化 `cues` 之一。无参数启动时仍从标准输入读取 `srt`、`duration` 和可选的 `offset_ms`。

```sh
curl -fsS http://127.0.0.1:8791/mymedia.subtitles.v1.SubtitlesService/Render -H 'Connect-Protocol-Version: 1' -H 'Content-Type: application/json' \
  --data '{"srt": "1\n00:00:01,000 --> 00:00:02,000\n你好", "duration": 5, "offsetMs": "500"}'
```

## 验证

准备稳定版 Rust、Python 3、FFmpeg、cargo-llvm-cov 0.8.7 和带 llvm-tools-preview 的 nightly-2026-12-20。执行 `bash ci/verify.sh` 完成静态检查、覆盖率验证及本地 TCP 冒烟测试。

[任务状态](tests/core/eligibility.rs)、[外挂导入](tests/core/intake.rs)、[语言识别](tests/core/language.rs)、[转写分段](tests/core/transcription.rs)和[原声时间轴核验](tests/core/timing/inspection.rs)使用合成数据。翻译测试使用回环服务。

`bash ci/coverage.sh` 对 build.rs、src 和 core/src 的行、函数、分支按原始计数要求 100%，检查 [命令行场景](tests/scenarios.txt) 和 [Rust 测试清单](tests/rust-cases.txt)。RPC 用内存连接验证真实请求解析、错误恢复和关闭。TCP 冒烟测试另需允许绑定本地端口。

## 源码导览

[服务入口](src/main.rs)负责监听和注册 [ConnectRPC 服务](src/rpc.rs)，[操作实现](src/operation.rs)负责输入和输出，[核心库](core/src)实现媒体规则。主服务通过 [search::resolve](core/src/search/resolve.rs) 取得字幕，核心库负责候选优先级、[按来源检索](core/src/discovery)与[字幕分类](core/src/captions)。[构建脚本](build.rs)按 [描述文件](src/rpc.bin) 生成 Rust 绑定。变更契约后运行 `(cd src && buf build rpc.proto --as-file-descriptor-set -o rpc.bin)`。回归用例见 [测试目录](tests/)，其中 [TCP 测试](tests/tcp.py) 核对二进制和 JSON 编码的一致性。

本项目采用 [Apache License 2.0](LICENSE)，请保留[署名声明](NOTICE)。

[文档站](docs/)由 [Pages 工作流](.github/workflows/pages.yml)验证并发布。修改后运行 `python3 tests/check_site.py` 和 `node --check docs/site.js`。
