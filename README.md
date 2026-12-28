# mymedia-subtitles · 字幕校时

独立 Rust 应用，可通过命令行、标准输入或 HTTP 调用。MyMedia 直接依赖 [核心库](core)，无需额外部署服务或共享数据库。

## 使用

在本目录执行 `cargo install --locked --path .`。也可运行 `docker build -t mymedia-subtitles .`，再执行 `docker run --rm -p 127.0.0.1:8791:8791 mymedia-subtitles`。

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
