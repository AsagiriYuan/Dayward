# 会员图标

循日用 SVG 轮廓、统一的圆角底和适应深浅主题的色彩区分服务。图标只用于辨认本地记录，平台名称与标识归相应权利人所有。

以下 14 份 SVG 取自 [Simple Icons 13.21.0](https://www.npmjs.com/package/simple-icons/v/13.21.0) 的 icons 目录，随附该版本的 [许可文件](LICENSE.md)和[免责声明](DISCLAIMER.md)。

- applemusic、bilibili、claude、github、googledrive、googlegemini、icloud
- neteasecloudmusic、netflix、notion、openai、spotify、steam、youtube

baidupan、deepseek、iqiyi、onedrive、quark、tencentvideo 使用循日绘制的简化图案。audio、cloud、spark、star、video 是本项目绘制的通用图标。

在 [src/icons.rs](../../../src/icons.rs) 中维护稳定标识、名称、颜色和匹配词。手选内置图标只保存标识，更新图案时应保留原标识。steam 与 deepseek 仅兼容原先的手选记录。图标在编译时嵌入程序，无需联网。

自定义平台由 [platform.rs](../../../src/icons/platform.rs) 将本地图片按比例放入 96 × 96 的透明画布，按原色显示。每条会员记录的可选 platform 字段包含平台名称和 Base64 编码的 PNG 缩略图。图标库按名称和图片内容去重。
