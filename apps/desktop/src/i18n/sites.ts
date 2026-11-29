// 后端存进数据、直接拿来显示的中文名字：素材的来源（src）、失败原因里的网站（fail.site）、登录过的网站、AI 助手的默认名字。
// 显示时用 tAny(name)（没有译文的原样显示，比如 YouTube）。这里用 N_ 标出来，词表里才有它们；
// 后端加了新的中文站点名（crates/nexusvl-core/src/errors.rs 的 site_name、login.rs 的 SITES），这里也要加。
import { N_ } from ".";

export const STORED_NAMES = [
  N_("Bilibili"),
  N_("Douyin"),
  N_("Weibo"),
  N_("RedNote"),
  N_("Kuaishou"),
  N_("WeChat"),
  N_("Tencent Video"),
  N_("iQIYI"),
  N_("Youku"),
  N_("Xigua Video"),
  N_("Zhihu"),
  N_("Mango TV"),
  N_("NetEase Cloud Music"),
  N_("Ximalaya"),
  // 素材库里本地导入的文件的来源
  N_("Local"),
  // MCP 客户端没报名字时的叫法（mcp.rs）
  N_("AI assistant"),
];
