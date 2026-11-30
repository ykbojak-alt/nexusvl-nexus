// 浏览器插件里不碰真网页也能测的部分：站点模块认帖子、字幕语言代码（发版前审查第 2、4、5、6 项）。
// 用法：node --test scripts/test-extension.mjs（不用装任何包）。网页上的行为（按钮、菜单、真网站的 DOM）见 docs/DESIGN.md 第 11 节的测试浏览器。
import { test } from 'node:test';
import assert from 'node:assert/strict';

// 站点模块只在调用时碰 document、Node，导入前给最少的几样
globalThis.document = { body: { id: 'body', parentElement: null }, querySelectorAll: () => [], querySelector: () => null, addEventListener: () => {} };
globalThis.Node = { DOCUMENT_POSITION_FOLLOWING: 4 };
globalThis.innerHeight = 800;
globalThis.location = { href: 'https://www.instagram.com/reels/DAbcdEf1234/' };

const ig = await import('../extension/lib/sites/instagram.js');
const subs = await import('../extension/lib/subs.js');

const loc = href => { const u = new URL(href); return { href: u.href, pathname: u.pathname, search: u.search, origin: u.origin, hostname: u.hostname }; };

test('Instagram：原声页 /reels/audio/<编号>/ 不是帖子（原来认成编号「audio」），编号后面不能再跟一段路径', () => {
  assert.equal(ig.codeOf('/reels/audio/1234567890123456/'), null);
  assert.equal(ig.codeOf('/reels/audio/'), null);
  assert.deepEqual(ig.codeOf('/reels/DAbcdEf1234/'), { kind: 'reel', code: 'DAbcdEf1234' });
  assert.deepEqual(ig.codeOf('/reel/DAbcdEf1234/?igsh=x'), { kind: 'reel', code: 'DAbcdEf1234' });
  assert.deepEqual(ig.codeOf('/some.user/p/C0de_-xyz12/'), { kind: 'p', code: 'C0de_-xyz12' });
  assert.deepEqual(ig.codeOf('https://www.instagram.com/p/C0de_-xyz12'), { kind: 'p', code: 'C0de_-xyz12' });
  assert.equal(ig.codeOf('/p/C0de_-xyz12/liked_by/'), null);
  assert.equal(ig.codeOf('/p/C0de_-xyz12/c/180000000/'), null);
  assert.equal(ig.codeOf('https://example.com/p/C0de_-xyz12/'), null);
  // 原声页上窗口正中的视频：认不出（不下、说明原因），不认成「audio」
  const v = { closest: () => null, getBoundingClientRect: () => ({ top: 0, bottom: 800, height: 800 }), paused: false };
  assert.equal(ig.owner(v, loc('https://www.instagram.com/reels/audio/1234567890123456/')), null);
});

test('Instagram Reels 按网址认：网址刚换不认，稳定一小段时间、视频在播才认；时长和下载引擎读回的差太多算没对上', async () => {
  const here = loc(location.href);
  const v = { closest: () => null, getBoundingClientRect: () => ({ top: 0, bottom: 800, height: 800 }), paused: false, duration: 12.4 };
  assert.equal(ig.owner(v, here), null, '网址刚换（第一次看到这个网址）');
  await new Promise(r => setTimeout(r, 800));
  const o = ig.owner(v, here);
  assert.equal(o && o.key, 'DAbcdEf1234');
  assert.equal(o.match('DAbcdEf1234', '', 12.0), true);
  assert.equal(o.match('DAbcdEf1234', '', 31), false, '网址还停在上一格、正中是另一个视频：时长对不上');
  assert.equal(o.match('DAbcdEf1234', '', null), true, '读回来没有时长时只比编号');
  assert.equal(o.match('Zzzzz99999', '', 12.0), false);
  // 暂停着、也不是网址换了以后最后开始播的那个：不认
  assert.equal(ig.owner({ ...v, paused: true }, here), null);
});

/** 假的链接：href、属于哪个帖子（closest 的结果）、在视频前面还是后面 */
const link = (href, post, before = true) => ({ getAttribute: () => href, closest: () => post, compareDocumentPosition: () => (before ? 4 : 2) });

test('Instagram 信息流：帖子里的帖子链接都是同一个编号才认，两个不同的编号认不出', () => {
  const art = { querySelectorAll: () => list };
  let list = [link('/p/AAAAA11111/', art), link('/p/AAAAA11111/liked_by/', art), link('/p/AAAAA11111/comments/', art)];
  const v = { closest: sel => (sel === 'article' ? art : null) };
  const here = loc('https://www.instagram.com/');
  assert.equal(ig.owner(v, here).key, 'AAAAA11111');
  list = [link('/p/AAAAA11111/', art), link('/reel/BBBBB22222/', art)];
  assert.equal(ig.owner(v, here), null);
  // 视频就在一个 Reel 的链接里（原声页、个人主页的格子）：用它
  const a = { getAttribute: () => '/reel/CCCCC33333/' };
  assert.equal(ig.owner({ closest: sel => (sel === 'a[href]' ? a : null) }, here).key, 'CCCCC33333');
});

test('字幕语言代码：B 站 AI 字幕 ai-zh 的语言是 zh（原来取成 ai，显示成「ai（ZH）」）', () => {
  assert.equal(subs.langBase('ai-zh'), 'zh');
  assert.equal(subs.langBase('AI-en'), 'en');
  assert.equal(subs.langCode('ai-zh'), 'zh');
  assert.equal(subs.langCode('en-orig'), 'en');
  assert.equal(subs.langBase('zh-Hans'), 'zh');
  assert.equal(subs.langBase('ai'), 'ai');
  assert.ok(subs.isAi('ai-en') && !subs.isAi('ain') && !subs.isAi('ai'));
  // 名字：浏览器自带的语言名（content.js 的 subName 用的就是它）
  assert.equal(new Intl.DisplayNames(['zh-CN'], { type: 'language' }).of(subs.langCode('ai-zh')), '中文');
});
