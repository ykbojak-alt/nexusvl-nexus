/* 菜单「字幕」那一节用的字幕语言代码（yt-dlp 给的代码：en、zh-Hans、en-orig、B 站的 ai-zh）。
 * 不碰 DOM，content.js 和 scripts/test-extension.mjs 都直接用。 */

/** B 站的 AI 字幕：yt-dlp 的 B 站提取器照搬 B 站的语言代码 ai-zh、ai-en（NexusCaptae 把它算作自动生成） */
export const isAi = c => /^ai[-_]./i.test(String(c || ''));

/** 显示名字用的代码：去掉 B 站 AI 字幕的 ai-、YouTube 原始语言自动字幕的 -orig（ai-zh → zh，en-orig → en） */
export const langCode = c => String(c || '').replace(/^ai[-_](?=.)/i, '').replace(/-orig$/i, '');

/** 语言（不带地区、文字）：zh-Hans → zh，ai-zh → zh。原来不去 ai-，B 站 AI 字幕的语言取成了「ai」，排序和「翻译成」都错 */
export const langBase = c => langCode(c).split(/[-_]/)[0].toLowerCase();
