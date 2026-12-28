# 片屿字幕校时更新记录

## 未发布

- 新增 [Lookup](src/rpc.proto)，一次查询公开库的两种影片指纹。子模块负责字幕来源、下载和候选筛选。

- 移除独立服务的旧 REST 路由。使用 [ConnectRPC Render](src/rpc.proto) 处理原始 SRT 或结构化时间轴，命令行和标准输入保持兼容。

## v1.0.0

- 校验 UTF-8 SRT 字幕，按毫秒平移时间轴，或用一段 PCM 音频估算固定延迟。
- 提供命令行、标准输入和 HTTP 接口，附带 OpenAPI 3.1 定义及 Linux AMD64、ARM64 镜像。
