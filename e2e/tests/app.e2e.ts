// Runs against the preview harness (e2e/harness, started by the runner): the
// real React UI over a stateful mock backend (harness/mock-backend.ts) that
// starts from four sample records and the app's real first-run settings
// (override per page with ?set=key:value). Every invoke is recorded in
// `window.__invokeLog`, so tests can assert both what the UI asked the backend
// to do and what the user then sees.
import { test } from '@e2e-dev/web';
import { expect } from 'e2e';

type Call = { cmd: string; args: Record<string, unknown> | null };

const SAMPLE = {
  pinned: { id: 90001, text: '项目周会：周五 15:00，先确认需求范围，再安排下周计划。' },
  chat: { id: 90002, text: '你好，资料已收到。我会在明天下午前给你反馈，谢谢。' },
  url: { id: 90003, text: 'https://example.com/project/overview' },
  rich: { id: 90004, text: '设计检查' },
};

// Collects uncaught errors, rejections and console.error (React reports render
// crashes caught by ErrorBoundary only there). Clears localStorage so state
// such as language or color mode does not leak between tests through the
// shared Chrome profile.
test.beforeEach(async ({ browser }) => {
  await browser.addInitScript(() => {
    try {
      localStorage.clear();
    } catch {
      // about:blank and other opaque origins have no storage.
    }
    const errors: string[] = [];
    (window as any).__pageErrors = errors;
    addEventListener('error', (e) => errors.push(`error: ${e.message}`));
    addEventListener('unhandledrejection', (e) => errors.push(`unhandledrejection: ${String(e.reason)}`));
    const consoleError = console.error.bind(console);
    console.error = (...args: unknown[]) => {
      errors.push(`console.error: ${args.map(String).join(' ')}`);
      consoleError(...args);
    };
  });
});

// Harness gaps, not app bugs: the mock refusing a command it does not
// implement, and Tauri modules the preview does not alias (e.g.
// @tauri-apps/api/app getVersion) reaching for the missing IPC bridge.
// Anything else fails the test.
const HARNESS_NOISE = ['audit preview:', "reading 'invoke'"];

test.afterEach(async ({ browser }) => {
  const errors = await browser.evaluate(() => ((window as any).__pageErrors ?? []) as string[]);
  expect(errors.filter((e) => !HARNESS_NOISE.some((noise) => e.includes(noise)))).toEqual([]);
});

const calls = (browser: { evaluate: (fn: () => Call[]) => Promise<Call[]> }) =>
  // Round-trip through JSON: args from the real data flow carry `undefined` fields.
  browser.evaluate(() => JSON.parse(JSON.stringify((window as any).__invokeLog ?? [])) as Call[]);

const resetCalls = (browser: { evaluate: (fn: () => null) => Promise<null> }) =>
  browser.evaluate(() => {
    ((window as any).__invokeLog ?? []).length = 0;
    return null;
  });

const clearPageErrors = (browser: { evaluate: (fn: () => null) => Promise<null> }) =>
  browser.evaluate(() => {
    ((window as any).__pageErrors ?? []).length = 0;
    return null;
  });

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

const callsTo = async (browser: Parameters<typeof calls>[0], cmd: string) =>
  (await calls(browser)).filter((c) => c.cmd === cmd);

test('主窗口：顶栏入口、搜索框、分类 Tab 与样例记录都渲染出来', async ({ app, screen }) => {
  await app.open('/');
  for (const name of ['设置', '标签管理', '清空记录']) {
    await expect(screen.getByRole('button', name)).toBeVisible();
  }
  await expect(screen.getByRole('textbox', '搜索复制过的内容')).toBeVisible();
  for (const tab of ['全部', '文字', '图片', '文件', '链接', '代码', '视频', '带格式']) {
    await expect(screen.getByRole('button', tab)).toBeVisible();
  }
  await expect(screen.getByRole('main').getByText(SAMPLE.chat.text)).toBeVisible();
  await expect(screen.getByRole('main').getByText(SAMPLE.url.text)).toBeVisible();
});

test('搜索：关键词只保留匹配记录，无结果显示空状态，清空后恢复', async ({ app, screen }) => {
  await app.open('/');
  // Whole <main> (list + detail pane): a hidden check over a narrower scope
  // passes vacuously when the item merely lives in another list.
  const main = screen.getByRole('main');
  const search = screen.getByRole('textbox', '搜索复制过的内容');
  await expect(main.getByText(SAMPLE.chat.text)).toBeVisible();

  await search.fill('周会');
  await expect(main.getByText(SAMPLE.pinned.text).first()).toBeVisible();
  await expect(main.getByText(SAMPLE.chat.text)).toBeHidden();
  await expect(main.getByText(SAMPLE.url.text)).toBeHidden();

  await search.fill('不存在的关键词xyz');
  await expect(screen.getByText('没找到记录，换个关键词试试。')).toBeVisible();

  await search.fill('');
  await expect(main.getByText(SAMPLE.chat.text)).toBeVisible();
});

test('分类 Tab：链接 / 图片 只显示对应类型，切回全部恢复', async ({ app, screen }) => {
  await app.open('/');
  const main = screen.getByRole('main');

  await expect(main.getByText(SAMPLE.chat.text)).toBeVisible();

  await screen.getByRole('button', '链接').tap();
  await expect(main.getByText(SAMPLE.url.text).first()).toBeVisible();
  await expect(main.getByText(SAMPLE.chat.text)).toBeHidden();
  await expect(screen.getByRole('button', '链接')).toHaveAttribute('class', /\bactive\b/);

  await screen.getByRole('button', '图片').tap();
  await expect(main.getByText(SAMPLE.url.text)).toBeHidden();
  await expect(main.getByText(SAMPLE.chat.text)).toBeHidden();

  await screen.getByRole('button', '全部').tap();
  await expect(main.getByText(SAMPLE.chat.text)).toBeVisible();
});

test('单击记录：请求粘贴该条（copy_to_clipboard, paste=true）', async ({ app, screen, browser }) => {
  await app.open('/');
  await resetCalls(browser);
  await screen.getByRole('main').getByText(SAMPLE.chat.text).tap();
  await expect.poll(() => callsTo(browser, 'copy_to_clipboard')).toEqual([
    expect.objectContaining({
      args: expect.objectContaining({ id: SAMPLE.chat.id, content: SAMPLE.chat.text, paste: true }),
    }),
  ]);
});

test('单击记录上的备注：粘贴该条，不打开备注编辑', async ({ app, browser }) => {
  await app.open('/');
  const noteCenter = () =>
    browser.evaluate((text: string) => {
      const row = [...document.querySelectorAll('.history-item')].find((e) => e.textContent?.includes(text));
      const note = row?.querySelector('.item-note-text');
      if (!note) return null;
      const r = note.getBoundingClientRect();
      return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    }, SAMPLE.pinned.text);
  await expect.poll(noteCenter).not.toBeNull();
  const note = (await noteCenter())!;
  await resetCalls(browser);
  await browser.mouse.move(note.x, note.y);
  await browser.mouse.down();
  await browser.mouse.up();
  await expect.poll(() => callsTo(browser, 'copy_to_clipboard')).toEqual([
    expect.objectContaining({ args: expect.objectContaining({ id: SAMPLE.pinned.id, paste: true }) }),
  ]);
  expect(await browser.evaluate(() => document.querySelector('.item-note-input') === null)).toBe(true);
});

test('详情侧栏：粘贴按钮粘贴当前选中项', async ({ app, screen, browser }) => {
  await app.open('/');
  const detail = screen.getByRole('complementary');
  await expect(detail.getByText(SAMPLE.pinned.text)).toBeVisible();
  for (const name of ['取消固定', '编辑标签', '编辑备注', '删除']) {
    await expect(detail.getByRole('button', name)).toBeVisible();
  }
  // AI is off on a fresh install, so its button is not offered.
  await expect(detail.getByRole('button', 'AI 助手')).toBeHidden();

  await resetCalls(browser);
  await detail.getByRole('button', '粘贴').tap();
  await expect.poll(() => callsTo(browser, 'copy_to_clipboard')).toEqual([
    expect.objectContaining({ args: expect.objectContaining({ id: SAMPLE.pinned.id, paste: true }) }),
  ]);
});

test('详情侧栏：开启 AI 助手后出现 AI 按钮', async ({ app, screen }) => {
  await app.open('/?set=ai_enabled:true');
  await expect(screen.getByRole('complementary').getByRole('button', 'AI 助手')).toBeVisible();
});

test('键盘：关闭方向键选择后，↓ + Enter 不会粘贴', async ({ app, screen, browser }) => {
  await app.open('/?set=app.arrow_key_selection:false');
  await expect(screen.getByRole('main').getByText(SAMPLE.chat.text)).toBeVisible();
  await resetCalls(browser);
  await browser.keyboard.press('ArrowDown');
  await sleep(150);
  await browser.keyboard.press('Enter');
  await sleep(500);
  expect(await callsTo(browser, 'copy_to_clipboard')).toEqual([]);
});

test('键盘：方向键选择默认开启，↓↓ 选到第二条，Enter 粘贴它', async ({ app, screen, browser }) => {
  await app.open('/');
  // Only macOS handles arrow selection in the page; on Windows the native
  // (Rust) keyboard hook does it (usesNativeNavigation), which the browser
  // harness does not have. CI runs on Linux, which takes the Windows path.
  const isMac = await browser.evaluate(() => /Mac/i.test(navigator.userAgent) || /Mac/i.test(navigator.platform));
  test.skip(!isMac, 'arrow navigation runs in the native hook outside macOS');
  await expect(screen.getByRole('main').getByText(SAMPLE.chat.text)).toBeVisible();
  await resetCalls(browser);
  // The app drops a repeat of the same arrow key within 90 ms (key-repeat
  // throttle in useKeyboardNavigation), so pace the presses like a person.
  await browser.keyboard.press('ArrowDown');
  await sleep(150);
  await browser.keyboard.press('ArrowDown');
  await sleep(150);
  await browser.keyboard.press('Enter');
  await expect.poll(() => callsTo(browser, 'copy_to_clipboard')).toEqual([
    expect.objectContaining({ args: expect.objectContaining({ id: SAMPLE.chat.id }) }),
  ]);
});

test('键盘：选中后按 Delete 删除；固定的不删，退格不删', async ({ app, screen, browser }) => {
  await app.open('/');
  const isMac = await browser.evaluate(() => /Mac/i.test(navigator.userAgent) || /Mac/i.test(navigator.platform));
  test.skip(!isMac, 'arrow navigation runs in the native hook outside macOS');
  const main = screen.getByRole('main');
  await expect(main.getByText(SAMPLE.chat.text).first()).toBeVisible();
  await resetCalls(browser);
  // First entry is pinned: Delete leaves it alone.
  await browser.keyboard.press('ArrowDown');
  await sleep(150);
  await browser.keyboard.press('Delete');
  await sleep(300);
  expect(await callsTo(browser, 'delete_clipboard_entry')).toEqual([]);
  // Second entry: plain Backspace is for the search box, Delete removes it.
  await browser.keyboard.press('ArrowDown');
  await sleep(150);
  await browser.keyboard.press('Backspace');
  await sleep(300);
  expect(await callsTo(browser, 'delete_clipboard_entry')).toEqual([]);
  await browser.keyboard.press('Delete');
  await expect.poll(() => callsTo(browser, 'delete_clipboard_entry')).toEqual([
    expect.objectContaining({ args: { id: SAMPLE.chat.id } }),
  ]);
  await expect(main.getByText(SAMPLE.chat.text)).toBeHidden();
});

test('键盘：Tab / Shift+Tab 切换分类，在搜索框里也能切且焦点不离开', async ({ app, screen, browser }) => {
  await app.open('/');
  const main = screen.getByRole('main');
  const isActive = /\bactive\b/;
  await expect(main.getByText(SAMPLE.chat.text).first()).toBeVisible();

  await browser.keyboard.press('Tab');
  await expect(screen.getByRole('button', '文字')).toHaveAttribute('class', isActive);
  await expect(main.getByText(SAMPLE.url.text)).toBeHidden();

  // 文字 → 图片 → 文件 → 链接
  for (let i = 0; i < 3; i += 1) await browser.keyboard.press('Tab');
  await expect(screen.getByRole('button', '链接')).toHaveAttribute('class', isActive);
  await expect(main.getByText(SAMPLE.url.text).first()).toBeVisible();
  await expect(main.getByText(SAMPLE.chat.text)).toBeHidden();

  await browser.keyboard.press('Shift+Tab');
  await expect(screen.getByRole('button', '文件')).toHaveAttribute('class', isActive);

  await screen.getByRole('textbox', '搜索复制过的内容').tap();
  await browser.keyboard.press('Tab');
  await expect(screen.getByRole('button', '链接')).toHaveAttribute('class', isActive);
  expect(await browser.evaluate(() => document.activeElement?.classList.contains('search-input') ?? false)).toBe(true);
});

test('键盘：选中后 Shift+Enter 只复制不粘贴，窗口不关，选中项不变', async ({ app, screen, browser }) => {
  await app.open('/');
  const isMac = await browser.evaluate(() => /Mac/i.test(navigator.userAgent) || /Mac/i.test(navigator.platform));
  test.skip(!isMac, 'arrow navigation runs in the native hook outside macOS');
  await expect(screen.getByRole('main').getByText(SAMPLE.chat.text).first()).toBeVisible();
  await resetCalls(browser);
  await browser.keyboard.press('ArrowDown');
  await sleep(150);
  await browser.keyboard.press('ArrowDown');
  await sleep(150);
  await browser.keyboard.press('Shift+Enter');
  await expect.poll(() => callsTo(browser, 'copy_to_clipboard')).toEqual([
    expect.objectContaining({ args: expect.objectContaining({ id: SAMPLE.chat.id, paste: false }) }),
  ]);
  await expect(screen.getByText('已复制')).toBeVisible();
  expect(await callsTo(browser, 'hide_window_cmd')).toEqual([]);

  // Still selected: Enter now pastes the same entry.
  await browser.keyboard.press('Enter');
  await expect
    .poll(async () => (await callsTo(browser, 'copy_to_clipboard')).map((c) => [c.args?.id, c.args?.paste]))
    .toEqual([
      [SAMPLE.chat.id, false],
      [SAMPLE.chat.id, true],
    ]);
});

test('删除：详情栏删除按钮删除当前项，列表中随之消失', async ({ app, screen, browser }) => {
  await app.open('/');
  const main = screen.getByRole('main');
  await expect(main.getByText(SAMPLE.pinned.text).first()).toBeVisible();
  await resetCalls(browser);
  await screen.getByRole('complementary').getByRole('button', '删除').tap();
  await expect.poll(() => callsTo(browser, 'delete_clipboard_entry')).toEqual([
    expect.objectContaining({ args: { id: SAMPLE.pinned.id } }),
  ]);
  await expect(main.getByText(SAMPLE.pinned.text)).toBeHidden();
  // The detail pane moves on to the next record, so its text shows twice.
  await expect(main.getByText(SAMPLE.chat.text).first()).toBeVisible();
});

test('清空记录：取消不清空，确认才清空', async ({ app, screen, browser }) => {
  await app.open('/');
  await resetCalls(browser);

  const notice = screen.getByText('固定和带标签的记录会保留。', { exact: false });
  await screen.getByRole('button', '清空记录').tap();
  await expect(notice).toBeVisible();
  await screen.getByRole('button', '取消').tap();
  await expect(notice).toBeHidden();
  expect(await callsTo(browser, 'clear_clipboard_history')).toEqual([]);

  await screen.getByRole('button', '清空记录').tap();
  await screen.getByRole('button', '清空').tap();
  await expect.poll(() => callsTo(browser, 'clear_clipboard_history')).toHaveLength(1);

  // Pinned and tagged records survive; the rest are gone.
  const main = screen.getByRole('main');
  await expect(main.getByText(SAMPLE.chat.text)).toBeHidden();
  await expect(main.getByText(SAMPLE.url.text)).toBeHidden();
  await expect(main.getByText(SAMPLE.pinned.text).first()).toBeVisible();
  await expect(main.getByText(SAMPLE.rich.text, { exact: false }).first()).toBeVisible();
});

test('设置：切换分组替换内容，修改选项会保存', async ({ app, screen, browser }) => {
  await app.open('/');
  await screen.getByRole('button', '设置').tap();
  await expect(screen.getByText('开机启动')).toBeVisible();

  await screen.getByRole('button', '外观设置').tap();
  await expect(screen.getByText('颜色模式')).toBeVisible();
  await expect(screen.getByText('开机启动')).toBeHidden();

  await resetCalls(browser);
  const dark = screen.getByRole('button', '深色');
  await dark.tap();
  await expect(dark).toHaveAttribute('aria-pressed', 'true');
  await expect.poll(() => callsTo(browser, 'save_setting')).toEqual([
    expect.objectContaining({ args: { key: 'app.color_mode', value: 'dark' } }),
  ]);
});

test('标签管理：面板列出后端返回的标签与计数', async ({ app, screen, browser }) => {
  await app.open('/');
  await resetCalls(browser);
  await screen.getByRole('button', '标签管理').tap();
  await expect(screen.getByText('代码片段')).toBeVisible();
  await expect(screen.getByText('链接收藏')).toBeVisible();
  await expect.poll(async () => (await callsTo(browser, 'get_all_tags_info')).length).toBeGreaterThan(0);
});

test('标签管理：选中某个标签按该标签加载记录', async ({ app, screen, browser }) => {
  await app.open('/');
  await screen.getByRole('button', '标签管理').tap();
  await expect(screen.getByText('代码片段')).toBeVisible();
  await resetCalls(browser);
  const chip = screen.getByRole('button', '链接收藏 · 13');
  await expect(chip).toHaveAttribute('aria-pressed', 'false');
  // The colour dot is its own control with its own label.
  await expect(screen.getByRole('button', '链接收藏: 标签颜色')).toBeAttached();
  await chip.tap();
  await expect.poll(() => callsTo(browser, 'get_tag_items')).toEqual([
    expect.objectContaining({ args: { tag: '链接收藏' } }),
  ]);
  await expect(chip).toHaveAttribute('aria-pressed', 'true');
  await expect(screen.getByText(/^#链接收藏/)).toBeVisible();
});

test('标签管理：全选与取消全选只影响当前标签，删除前确认数量', async ({ app, screen, browser }) => {
  await app.open('/');
  await screen.getByRole('button', '标签管理').tap();
  await screen.getByRole('button', '工作 · 14').tap();
  const manage = screen.getByRole('button', '管理记录');
  const selectAll = screen.getByRole('button', '全选');
  const remove = screen.getByRole('button', '删除所选');
  await manage.tap();
  await selectAll.tap();
  await screen.getByRole('button', '取消全选').tap();
  await expect.poll(() => browser.evaluate(() => document.querySelectorAll('.tag-manager-card.selected').length)).toBe(0);
  await selectAll.tap();
  await screen.getByRole('button', '链接收藏 · 13').tap();
  await manage.tap();
  await expect.poll(() => browser.evaluate(() => document.querySelectorAll('.tag-manager-card.selected').length)).toBe(0);

  await screen.getByRole('button', '工作 · 14').tap();
  await manage.tap();
  await selectAll.tap();
  await remove.tap();
  const dialog = screen.getByRole('dialog', '删除记录');
  await expect(dialog.getByText(/「工作」.*14 条记录/)).toBeVisible();
  await dialog.getByRole('button', '取消').tap();
  await expect.poll(() => callsTo(browser, 'delete_tag_entries')).toEqual([]);
  await resetCalls(browser);
  await remove.tap();
  await dialog.getByRole('button', '删除').tap();
  await expect.poll(() => callsTo(browser, 'delete_tag_entries')).toEqual([
    expect.objectContaining({ args: { tag: '工作', ids: Array.from({ length: 14 }, (_, i) => 70000 + i) } }),
  ]);
  await expect(screen.getByText(/^#工作 · 0$/)).toBeVisible();
  await expect(screen.getByRole('button', '工作 · 0')).toBeVisible();
  // The command's change event must not trigger another tag reload mid-delete.
  expect(await callsTo(browser, 'get_tag_items')).toHaveLength(1);
  expect(await callsTo(browser, 'delete_clipboard_entry')).toEqual([]);
});

test('标签管理：重命名时输入法确认候选的 Enter 不会提交', async ({ app, screen, browser }) => {
  await app.open('/');
  await screen.getByRole('button', '标签管理').tap();
  await screen.getByRole('button', '链接收藏 · 13').tap();
  await screen.getByRole('button', '链接收藏: 标签操作').tap();
  await screen.getByRole('menuitem', '重命名').tap();
  await screen.getByDisplayValue('链接收藏').fill('收藏夹');
  await resetCalls(browser);
  // The Enter that picks an IME candidate arrives while still composing.
  await browser.evaluate(() => {
    document.activeElement?.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Enter', keyCode: 229, isComposing: true, bubbles: true }),
    );
    return null;
  });
  await sleep(300);
  expect(await callsTo(browser, 'rename_tag_globally')).toEqual([]);
  await expect(screen.getByDisplayValue('收藏夹')).toBeVisible();

  await browser.keyboard.press('Enter');
  await expect.poll(() => callsTo(browser, 'rename_tag_globally')).toEqual([
    expect.objectContaining({ args: { oldName: '链接收藏', newName: '收藏夹' } }),
  ]);
});

// In split view the per-row buttons are hidden by design (split-view.css) and
// live in the detail pane's action bar; hovering a row makes it the pane's item.
test('固定：悬停记录后，详情栏的固定按钮作用于该条', async ({ app, screen, browser }) => {
  await app.open('/');
  const detail = screen.getByRole('complementary');
  await expect(screen.getByRole('main').getByText(SAMPLE.chat.text)).toBeVisible();
  await expect(detail.getByText(SAMPLE.chat.text)).toBeHidden();
  const center = await browser.evaluate((text: string) => {
    const row = [...document.querySelectorAll('.history-item')].find((e) => (e as HTMLElement).innerText.includes(text))!;
    const r = row.getBoundingClientRect();
    return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
  }, SAMPLE.chat.text);
  await browser.mouse.move(center.x, center.y);
  await expect(detail.getByText(SAMPLE.chat.text)).toBeVisible();
  await resetCalls(browser);
  await detail.getByRole('button', '固定').tap();
  await expect.poll(() => callsTo(browser, 'toggle_clipboard_pin')).toEqual([
    expect.objectContaining({ args: { id: SAMPLE.chat.id, isPinned: true } }),
  ]);
});

// Rows scrolling under a pointer that stays put fire mouseover too; that
// used to pull the detail pane off the row the arrow keys had selected.
test('双栏：方向键选择时，停着的鼠标不会把详情切走；鼠标一动详情就跟着悬停', async ({ app, browser }) => {
  await browser.setViewport({ width: 900, height: 700 });
  await app.open('/?stress=60');
  // The page moves the selection itself only on macOS (see the arrow test above).
  const isMac = await browser.evaluate(() => /Mac/i.test(navigator.userAgent) || /Mac/i.test(navigator.platform));
  test.skip(!isMac, 'arrow navigation runs in the native hook outside macOS');
  await expect.poll(() => browser.evaluate(() => document.querySelectorAll('.history-item').length)).toBeGreaterThan(5);
  const rowPoint = (index: number) =>
    browser.evaluate((i: number) => {
      const r = document.querySelectorAll('.history-item')[i].getBoundingClientRect();
      return { x: r.left + 30, y: r.top + r.height / 2 };
    }, index);
  const state = () =>
    browser.evaluate(() => {
      const n = (el: Element | null) => (el ? el.id : '-');
      return { selected: n(document.querySelector('.history-item.selected')), pane: n(document.querySelector('.history-item.detail-focused')) };
    });

  const start = await rowPoint(2);
  await browser.mouse.move(start.x, start.y);
  await new Promise((r) => setTimeout(r, 300));
  for (let i = 0; i < 10; i++) {
    await browser.keyboard.press('ArrowDown');
    await new Promise((r) => setTimeout(r, 250));
    const { selected, pane } = await state();
    expect(pane).toBe(selected);
  }

  // A real move hands the pane back to hover.
  const { selected } = await state();
  const other = await browser.evaluate((id: string) => {
    const rows = [...document.querySelectorAll('.history-item')];
    const row = rows.find((e) => e.id !== id && e.getBoundingClientRect().top > 80)!;
    const r = row.getBoundingClientRect();
    return { id: row.id, x: r.left + 40, y: r.top + r.height / 2 };
  }, selected);
  await browser.mouse.move(other.x, other.y);
  await expect.poll(async () => (await state()).pane).toBe(other.id);
});

// Drives the keys through the native navigation event (how Windows and Linux
// deliver the arrows), so it runs on every platform.
test('鼠标和方向键共用一个选中项：鼠标移到哪条就选中哪条，方向键从那里继续；鼠标一动又回到鼠标所在的行', async ({ app, browser }) => {
  await browser.setViewport({ width: 420, height: 700 });
  await app.open('/?stress=60&set=app.arrow_key_selection:true,app.hide_unselected_item_actions:true');
  await expect.poll(() => browser.evaluate(() => (window as any).__listenerCount('navigation-action'))).toBeGreaterThan(0);
  await expect.poll(() => browser.evaluate(() => document.querySelectorAll('.history-item').length)).toBeGreaterThan(6);
  const rows = await browser.evaluate(() =>
    [...document.querySelectorAll('.history-item')].slice(0, 7).map((row) => {
      const r = row.getBoundingClientRect();
      return { id: row.id, x: r.left + 60, y: r.top + r.height / 2 };
    }),
  );
  const state = () =>
    browser.evaluate((id: string) => {
      const row = document.getElementById(id)!;
      const actions = row.querySelector('.item-actions');
      return {
        selected: [...document.querySelectorAll('.history-item.selected')].map((e) => e.id),
        hoveredOutline: getComputedStyle(row).outlineStyle,
        hoveredActions: actions ? getComputedStyle(actions).visibility : '-',
      };
    }, rows[1].id);
  const pressDown = async () => {
    await browser.evaluate(() => {
      for (const cb of (window as any).__tiezEventHandlers.get('navigation-action')) cb({ payload: 'down' });
      return null;
    });
    await new Promise((r) => setTimeout(r, 150));
  };

  // A row the pointer moves onto becomes the one selection.
  await browser.mouse.move(rows[1].x - 10, rows[1].y);
  await browser.mouse.move(rows[1].x, rows[1].y);
  await expect.poll(async () => (await state()).selected).toEqual([rows[1].id]);

  // The keys go on from there (no scrolling this close to the top); the row
  // under the resting pointer is not marked.
  await pressDown();
  await pressDown();
  await expect.poll(async () => (await state()).selected).toEqual([rows[3].id]);
  expect(await state()).toEqual({ selected: [rows[3].id], hoveredOutline: 'none', hoveredActions: 'hidden' });

  // A real move hands the selection back to the row under the pointer.
  await browser.mouse.move(rows[1].x + 20, rows[1].y);
  await expect.poll(async () => (await state()).selected).toEqual([rows[1].id]);
  expect((await state()).hoveredActions).toBe('visible');
});

// On Windows the keyboard hook takes Esc before the page. It learns from
// set_menu_open that a menu is open and then sends "close-menu" instead of
// hiding the window; these tests play the hook's part.
const sendNavigationAction = (browser: { evaluate: (fn: (action: string) => null, action: string) => Promise<null> }, action: string) =>
  browser.evaluate((payload: string) => {
    for (const cb of [...(window as any).__tiezEventHandlers.get('navigation-action')]) cb({ payload });
    return null;
  }, action);
const menuOpenForBackend = async (browser: Parameters<typeof calls>[0]) =>
  (await callsTo(browser, 'set_menu_open')).at(-1)?.args?.open;

test('排序菜单：Esc 只关菜单，窗口不隐藏；关掉后上下键和 Enter 照常可用', async ({ app, screen, browser }) => {
  await app.open('/');
  await expect(screen.getByRole('main').getByText(SAMPLE.chat.text)).toBeVisible();
  await expect.poll(() => browser.evaluate(() => (window as any).__listenerCount('navigation-action'))).toBeGreaterThan(0);
  await resetCalls(browser);
  await screen.getByRole('button', /^记录排序/).tap();
  const menu = screen.getByRole('menu', '记录排序');
  await expect(menu).toBeVisible();
  await expect.poll(() => menuOpenForBackend(browser)).toBe(true);

  await sendNavigationAction(browser, 'close-menu');
  await expect(menu).toBeHidden();
  await expect.poll(() => menuOpenForBackend(browser)).toBe(false);
  await sleep(300);
  expect(await callsTo(browser, 'hide_window_cmd')).toEqual([]);

  await sendNavigationAction(browser, 'down');
  await sleep(150);
  await sendNavigationAction(browser, 'down');
  await sleep(150);
  await sendNavigationAction(browser, 'enter');
  await expect.poll(() => callsTo(browser, 'copy_to_clipboard')).toEqual([
    expect.objectContaining({ args: expect.objectContaining({ id: SAMPLE.chat.id }) }),
  ]);
});

test('详情栏 AI 菜单：Esc 只关菜单，窗口不隐藏', async ({ app, screen, browser }) => {
  await app.open('/?set=ai_enabled:true');
  const popover = () => browser.evaluate(() => document.querySelectorAll('.detail-action-popover').length);
  await screen.getByRole('complementary').getByRole('button', 'AI 助手').tap();
  await expect.poll(popover).toBe(1);
  await expect.poll(() => menuOpenForBackend(browser)).toBe(true);
  await sendNavigationAction(browser, 'close-menu');
  await expect.poll(popover).toBe(0);
  await expect.poll(() => menuOpenForBackend(browser)).toBe(false);
  await sleep(300);
  expect(await callsTo(browser, 'hide_window_cmd')).toEqual([]);
});

test('紧凑模式的更多菜单：Esc 只关菜单，窗口不隐藏', async ({ app, screen, browser }) => {
  await browser.setViewport({ width: 420, height: 700 });
  await app.open('/?compact=1');
  const box = (selector: string) =>
    browser.evaluate((s: string) => {
      const r = document.querySelector(s)?.getBoundingClientRect();
      return r && r.width > 0 ? { x: r.left, y: r.top, width: r.width, height: r.height } : null;
    }, selector);
  await expect.poll(() => box('.history-item.compact')).not.toBeNull();
  const row = (await box('.history-item.compact'))!;
  await browser.mouse.move(row.x + 60, row.y + row.height / 2);
  // A plain mouse click: tap() may first scroll the page by a pixel, and the
  // menu closes on any scroll.
  await expect.poll(() => box('.compact-more-btn')).not.toBeNull();
  const button = (await box('.compact-more-btn'))!;
  await browser.mouse.move(button.x + button.width / 2, button.y + button.height / 2);
  await browser.mouse.down();
  await browser.mouse.up();
  const menu = screen.getByRole('menu', '更多操作');
  await expect(menu).toBeVisible();
  await expect.poll(() => menuOpenForBackend(browser)).toBe(true);
  await sendNavigationAction(browser, 'close-menu');
  await expect(menu).toBeHidden();
  await expect.poll(() => menuOpenForBackend(browser)).toBe(false);
  await sleep(300);
  expect(await callsTo(browser, 'hide_window_cmd')).toEqual([]);
});

// Runs the page as on Windows, with the test playing the keyboard hook: it
// takes Delete and sends "delete" unless the search box has focus.
test('Windows：搜索框里 Delete 在文字中间只删字，光标在末尾才删选中的记录；离开搜索框照常删记录', async ({ app, screen, browser }) => {
  await browser.addInitScript(() => {
    Object.defineProperty(navigator, 'userAgent', { get: () => 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/140.0.0.0' });
    Object.defineProperty(navigator, 'platform', { get: () => 'Win32' });
  });
  await app.open('/');
  const main = screen.getByRole('main');
  await expect(main.getByText(SAMPLE.chat.text)).toBeVisible();
  await expect.poll(() => browser.evaluate(() => (window as any).__listenerCount('navigation-action'))).toBeGreaterThan(0);
  const searchFocused = async () => (await callsTo(browser, 'set_search_focused')).at(-1)?.args?.focused ?? false;
  const pressDelete = async () => {
    if (await searchFocused()) await browser.keyboard.press('Delete');
    else await sendNavigationAction(browser, 'delete');
    await sleep(300);
  };
  const deleted = async () => (await callsTo(browser, 'delete_clipboard_entry')).map((c) => c.args?.id);

  const search = screen.getByRole('textbox', '搜索复制过的内容');
  await search.tap();
  await search.fill('资料');
  await expect(main.getByText(SAMPLE.url.text)).toBeHidden();
  await sendNavigationAction(browser, 'down');
  await sleep(150);

  // Caret between the two characters: Delete edits the text.
  await browser.keyboard.press('ArrowLeft');
  await pressDelete();
  expect(await deleted()).toEqual([]);
  await expect.poll(() => search.inputValue()).toBe('资');

  // Caret at the end: nothing left to edit, so it deletes the selected entry.
  await sleep(500);
  await sendNavigationAction(browser, 'down');
  await sleep(150);
  await pressDelete();
  await expect.poll(deleted).toEqual([SAMPLE.chat.id]);
  expect(await search.inputValue()).toBe('资');

  // Outside the search box the hook deletes the selected entry as before.
  await search.fill('');
  await expect(main.getByText(SAMPLE.url.text)).toBeVisible();
  await browser.evaluate(() => {
    (document.activeElement as HTMLElement | null)?.blur();
    return null;
  });
  await expect.poll(searchFocused).toBe(false);
  await sleep(500);
  await sendNavigationAction(browser, 'down');
  await sleep(150);
  await sendNavigationAction(browser, 'down');
  await sleep(150);
  await pressDelete();
  await expect.poll(async () => (await deleted()).length).toBe(2);
});

test('搜索框里按住 Delete：后面的字删完后不会接着删记录', async ({ app, screen, browser }) => {
  await app.open('/');
  const main = screen.getByRole('main');
  await expect(main.getByText(SAMPLE.chat.text)).toBeVisible();
  await expect.poll(() => browser.evaluate(() => (window as any).__listenerCount('navigation-action'))).toBeGreaterThan(0);
  const search = screen.getByRole('textbox', '搜索复制过的内容');
  await search.tap();
  await search.fill('资料');
  await expect(main.getByText(SAMPLE.url.text)).toBeHidden();
  await sendNavigationAction(browser, 'down');
  await sleep(150);
  await browser.keyboard.press('ArrowLeft');
  // The first press deletes the character; the repeats of the held key follow.
  await browser.keyboard.press('Delete');
  await browser.evaluate(() => {
    for (let i = 0; i < 5; i += 1) {
      document.activeElement!.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'Delete', code: 'Delete', repeat: true, bubbles: true, cancelable: true }),
      );
    }
    return null;
  });
  await expect.poll(() => search.inputValue()).toBe('资');
  await sleep(500);
  expect(await callsTo(browser, 'delete_clipboard_entry')).toEqual([]);
});

test('没有菜单时的 Esc 仍会隐藏窗口', async ({ app, screen, browser }) => {
  await app.open('/');
  await expect(screen.getByRole('main').getByText(SAMPLE.chat.text)).toBeVisible();
  await expect.poll(() => browser.evaluate(() => (window as any).__listenerCount('navigation-action'))).toBeGreaterThan(0);
  await resetCalls(browser);
  // The menu closed while the key was on its way.
  await sendNavigationAction(browser, 'close-menu');
  await expect.poll(async () => (await callsTo(browser, 'hide_window_cmd')).length).toBe(1);
});

// The preview exposes window.__pushItem in place of the backend's
// clipboard-update event; this checks how the list takes a new record.
test('新复制的内容：出现在未固定记录的最前面，固定项仍在顶部', async ({ app, browser }) => {
  await app.open('/');
  // Push only once the app listens for clipboard-updated, like the real backend
  // event arriving after startup.
  await expect.poll(() => browser.evaluate(() => (window as any).__listenerCount('clipboard-updated'))).toBeGreaterThan(0);
  await browser.evaluate(() => {
    (window as any).__pushItem({
      id: 95555, content_type: 'text', content: '新复制的内容 E2E', preview: '新复制的内容 E2E',
      source_app: '终端', timestamp: Date.now(), is_pinned: false, tags: [], use_count: 0,
    });
    return null;
  });
  const order = () =>
    browser.evaluate(() =>
      [...document.querySelectorAll('.history-item')].map((e) => (e as HTMLElement).innerText),
    );
  await expect.poll(async () => (await order()).findIndex((t) => t.includes('新复制的内容 E2E'))).toBe(1);
  expect((await order())[0]).toContain('项目周会');
});

// Show / hide is only offered while 隐藏隐私 hides something; any case of a
// sensitive tag name counts.
test('隐私：关闭「隐藏隐私」时不显示小眼睛，打开后可以显示和隐藏', async ({ app, screen, browser }) => {
  const SECRET = 'Wi-Fi 密码：E2E-secret';
  const pushSecret = async (tag: string) => {
    await expect.poll(() => browser.evaluate(() => (window as any).__listenerCount('clipboard-updated'))).toBeGreaterThan(0);
    await browser.evaluate(([text, tagName]: string[]) => {
      (window as any).__pushItem({
        id: 95601, content_type: 'text', content: text, preview: text,
        source_app: '微信', timestamp: Date.now(), is_pinned: false, tags: [tagName], use_count: 0,
      });
      return null;
    }, [SECRET, tag]);
  };
  const hoverSecret = async (tag: string) => {
    const rowCenter = () =>
      browser.evaluate((text: string) => {
        // The row shows a masked preview while hidden; its tag stays readable.
        const row = [...document.querySelectorAll('.history-item')].find((e) => e.textContent?.includes(text));
        if (!row) return null;
        const r = row.getBoundingClientRect();
        return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
      }, tag);
    await expect.poll(rowCenter).not.toBeNull();
    const center = (await rowCenter())!;
    await browser.mouse.move(center.x, center.y);
  };
  const detail = screen.getByRole('complementary');

  await app.open('/');
  await pushSecret('密码');
  await hoverSecret('密码');
  await expect(detail.getByText(SECRET)).toBeVisible();
  expect(await browser.evaluate(() => document.querySelectorAll('[title="显示/隐藏敏感内容"], [aria-label="显示/隐藏敏感内容"]').length)).toBe(0);

  // A tag in other capitals counts too.
  await app.open('/?set=app.privacy_protection:true');
  await pushSecret('Password');
  await hoverSecret('Password');
  await expect(detail.getByText('已隐藏敏感内容')).toBeVisible();
  await detail.getByRole('button', '显示/隐藏敏感内容').tap();
  await expect(detail.getByText(SECRET)).toBeVisible();
  // Revealed, the same button reads 隐藏.
  await detail.getByRole('button', '隐藏').tap();
  await expect(detail.getByText('已隐藏敏感内容')).toBeVisible();
});

// The tag list under the search box sits over the records. A tag used to act
// on mouse-down and close the list, so the release landed on (and pasted) the
// record underneath.
test('搜索框标签：点击标签只筛选，不会粘贴下面的记录', async ({ app, screen, browser }) => {
  // Narrow, without the detail pane, the tag list covers the first records.
  await browser.setViewport({ width: 460, height: 650 });
  await app.open('/');
  await screen.getByRole('textbox', '搜索复制过的内容').tap();
  // A tag whose chip sits over a record, as in the report.
  const chip = () =>
    browser.evaluate(() => {
      for (const el of document.querySelectorAll('.tag-filter-chip')) {
        const r = el.getBoundingClientRect();
        const x = r.left + r.width / 2, y = r.top + r.height / 2;
        if (document.elementsFromPoint(x, y).some((e) => e.closest('.history-item'))) {
          return { x, y, tag: (el as HTMLElement).dataset.tag! };
        }
      }
      return null;
    });
  await expect.poll(chip).not.toBeNull();
  const at = (await chip())!;
  await resetCalls(browser);
  await browser.mouse.move(at.x, at.y);
  await browser.mouse.down();
  await browser.mouse.up();
  await new Promise((r) => setTimeout(r, 500));
  expect(await callsTo(browser, 'copy_to_clipboard')).toEqual([]);
  await expect
    .poll(() => browser.evaluate(() => (document.querySelector('input[aria-label="搜索复制过的内容"], input[placeholder="搜索复制过的内容"]') as HTMLInputElement | null)?.value ?? ''))
    .toBe(`tag:${at.tag}`);
});

// The mock backend knows more tags than the sample records carry, like a tag
// just created or one that sits only on older records.
test('标签：搜索框下拉和编辑标签时，都列出当前记录上没有的标签', async ({ app, screen, browser }) => {
  await app.open('/');
  await expect(screen.getByRole('main').getByText(SAMPLE.chat.text)).toBeVisible();
  await screen.getByRole('textbox', '搜索复制过的内容').tap();
  const chips = () =>
    browser.evaluate(() => [...document.querySelectorAll('.tag-filter-chip')].map((e) => (e as HTMLElement).dataset.tag));
  await expect.poll(chips).toEqual(expect.arrayContaining(['工作', '设计', '旅行', '读书笔记']));

  await screen.getByRole('complementary').getByRole('button', '编辑标签').tap();
  const suggestions = () =>
    browser.evaluate(() => document.querySelector('.detail-tag-suggestions')?.textContent ?? '');
  await expect.poll(suggestions).toContain('旅行');
});

test('列表：隐藏窗口后回到顶部；窗口开着时只是重新获得焦点，位置不变', async ({ app, browser }) => {
  await browser.setViewport({ width: 420, height: 700 });
  await app.open('/?stress=60');
  await expect.poll(() => browser.evaluate(() => (window as any).__listenerCount('clipboard-hidden'))).toBeGreaterThan(0);
  const scrollTop = () =>
    browser.evaluate(() => Math.round(document.querySelector('[data-virtuoso-scroller]')?.scrollTop ?? -1));
  const send = (name: string) =>
    browser.evaluate((event: string) => {
      for (const cb of [...((window as any).__tiezEventHandlers.get(event) ?? [])]) cb({ payload: null });
      return null;
    }, name);
  // The list has to be laid out before it can scroll that far.
  await expect
    .poll(() => browser.evaluate(() => document.querySelector('[data-virtuoso-scroller]')?.scrollHeight ?? 0))
    .toBeGreaterThan(3000);
  await browser.evaluate(() => {
    document.querySelector('[data-virtuoso-scroller]')!.scrollTop = 1200;
    return null;
  });
  await sleep(300);
  expect(await scrollTop()).toBeGreaterThan(1000);

  await send('clipboard-shown');
  await sleep(400);
  expect(await scrollTop()).toBeGreaterThan(1000);

  await send('clipboard-hidden');
  await expect.poll(scrollTop).toBe(0);
  await send('clipboard-shown');
  await sleep(400);
  expect(await scrollTop()).toBe(0);
});

// The tag list floats over the records: a see-through fill lets their text
// show through the tag names. Keep in step with THEMES in src/shared/config/themes.ts.
const THEME_IDS = ['mica', 'macos', 'acrylic', 'retro', 'sticky-note', 'paper', 'terminal', 'receipt', 'ink'];

test('搜索框标签：每个主题的浅色和深色下，标签列表都不透出下面的记录', async ({ app, browser }) => {
  const fills: string[] = [];
  for (const theme of THEME_IDS) {
    for (const mode of ['light', 'dark']) {
      await app.open(`/?set=app.theme:${theme},app.color_mode:${mode}`);
      // The terminal theme has its own placeholder, so find the box by class.
      const box = () =>
        browser.evaluate(() => {
          const r = document.querySelector('.search-input')?.getBoundingClientRect();
          return r ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : null;
        });
      await expect.poll(box).not.toBeNull();
      const at = (await box())!;
      await browser.mouse.move(at.x, at.y);
      await browser.mouse.down();
      await browser.mouse.up();
      const fill = () =>
        browser.evaluate(() => {
          const list = document.querySelector('.tags-dropdown');
          return list ? getComputedStyle(list).backgroundColor : null;
        });
      await expect.poll(fill).not.toBeNull();
      fills.push(`${theme} ${mode} ${await fill()}`);
    }
  }
  const alpha = (color: string) => {
    const parts = color.match(/rgba?\(([^)]+)\)/)?.[1].split(',') ?? [];
    return parts.length === 4 ? Number(parts[3]) : parts.length === 3 ? 1 : 0;
  };
  expect(fills.filter((f) => alpha(f.slice(f.indexOf('rgb'))) < 0.9)).toEqual([]);
});

// The sticky note theme's buttons are full pills. A box of several lines that
// takes the button radius turns into an oval and its content spills out.
test('标签编辑框和标签菜单：每个主题的浅色和深色下，圆角都不超过 12px', async ({ app, browser }) => {
  const click = (selector: string) =>
    browser.evaluate((s: string) => {
      const button = document.querySelector<HTMLElement>(s);
      button?.click();
      return button !== null;
    }, selector);
  const radius = (selector: string) =>
    browser.evaluate((s: string) => {
      const box = document.querySelector(s);
      return box ? parseFloat(getComputedStyle(box).borderTopLeftRadius) : null;
    }, selector);
  const tooRound: string[] = [];
  for (const theme of THEME_IDS) {
    for (const mode of ['light', 'dark']) {
      await app.open(`/?set=app.theme:${theme},app.color_mode:${mode}`);
      const check = async (selector: string) => {
        await expect.poll(() => radius(selector)).not.toBeNull();
        const value = (await radius(selector))!;
        if (value > 12) tooRound.push(`${theme} ${mode} ${selector} ${value}px`);
      };
      await expect.poll(() => click('.detail-actions button[aria-label="编辑标签"]')).toBe(true);
      await check('.detail-tag-editor');
      await check('.detail-tag-input-row .tag-input');
      await expect.poll(() => click('button[title="标签管理"]')).toBe(true);
      await expect.poll(() => click('.tag-target-action-btn')).toBe(true);
      await check('.tag-manager-action-menu');
    }
  }
  expect(tooRound).toEqual([]);
});

// macOS cuts the window to a 16pt corner. A border drawn with a smaller radius
// runs outside that cut and disappears in the corners.
test('Mac 主窗口：每个主题的浅色和深色下，外框圆角都和系统窗口一致', async ({ app, browser }) => {
  await browser.addInitScript(() => {
    Object.defineProperty(navigator, 'platform', { get: () => 'MacIntel' });
  });
  const wrong: string[] = [];
  // Mica is Windows only; a Mac shows the macOS theme instead.
  for (const theme of THEME_IDS.filter((id) => id !== 'mica')) {
    for (const mode of ['light', 'dark']) {
      await app.open(`/?set=app.theme:${theme},app.color_mode:${mode}`);
      const themed = () => browser.evaluate((t: string) => document.body.classList.contains(`theme-${t}`), theme);
      await expect.poll(themed).toBe(true);
      const radii = await browser.evaluate(() =>
        [document.documentElement, document.body, document.getElementById('root')!].map((e) => getComputedStyle(e).borderTopLeftRadius).join(' '),
      );
      if (radii !== '16px 16px 16px') wrong.push(`${theme} ${mode} ${radii}`);
    }
  }
  expect(wrong).toEqual([]);
});

// Only a press and release on the same record pastes it.
test('记录：在别处按下、到记录上松开不会粘贴', async ({ app, browser }) => {
  await app.open('/');
  const rowCenter = () =>
    browser.evaluate((text: string) => {
      const row = [...document.querySelectorAll('.history-item')].find((e) => e.textContent?.includes(text));
      if (!row) return null;
      const r = row.getBoundingClientRect();
      return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    }, SAMPLE.chat.text);
  await expect.poll(rowCenter).not.toBeNull();
  const row = (await rowCenter())!;
  const header = await browser.evaluate(() => {
    const r = document.querySelector('[role="banner"], header')!.getBoundingClientRect();
    return { x: r.left + 8, y: r.top + r.height / 2 };
  });
  await resetCalls(browser);
  await browser.mouse.move(header.x, header.y);
  await browser.mouse.down();
  await browser.mouse.move(row.x, row.y);
  await browser.mouse.up();
  await new Promise((r) => setTimeout(r, 500));
  expect(await callsTo(browser, 'copy_to_clipboard')).toEqual([]);

  // A press and release on the record still pastes it.
  await browser.mouse.down();
  await browser.mouse.up();
  await expect.poll(() => callsTo(browser, 'copy_to_clipboard')).toEqual([
    expect.objectContaining({ args: expect.objectContaining({ id: SAMPLE.chat.id, paste: true }) }),
  ]);
});

test('紧凑模式：列表条目使用紧凑布局，默认模式不使用', async ({ app, browser }) => {
  const compactItems = () => browser.evaluate(() => document.querySelectorAll('.history-item.compact').length);
  await app.open('/');
  await expect.poll(() => browser.evaluate(() => document.querySelectorAll('.history-item').length)).toBeGreaterThan(0);
  expect(await compactItems()).toBe(0);

  await app.open('/?compact=1');
  await expect.poll(compactItems).toBeGreaterThan(0);
});

// The compact grip used to collapse to zero height, so a press there started
// dragging the entry out to other apps instead of reordering.
test('紧凑模式：拖动固定项的手柄可以调整顺序', async ({ app, browser }) => {
  await app.open('/?compact=1');
  await expect.poll(() => browser.evaluate(() => (window as any).__listenerCount('clipboard-updated'))).toBeGreaterThan(0);
  const SECOND = { id: 95701, text: '第二条固定 E2E' };
  await browser.evaluate(([id, text]: [number, string]) => {
    (window as any).__pushItem({ id, content: text, preview: text, source_app: '备忘录', is_pinned: true, pinned_order: 2 });
    return null;
  }, [SECOND.id, SECOND.text]);
  const pinnedOrder = () =>
    browser.evaluate(() =>
      [...document.querySelectorAll('.pinned-reorder [data-clipboard-item-id]')].map((e) => Number((e as HTMLElement).dataset.clipboardItemId)),
    );
  await expect.poll(pinnedOrder).toEqual([SECOND.id, SAMPLE.pinned.id]);

  const geometry = () =>
    browser.evaluate(([dragId, belowId]: number[]) => {
      const handle = document.querySelector(`[data-clipboard-item-id="${dragId}"] .drag-handle`)!.getBoundingClientRect();
      const below = document.querySelector(`[data-clipboard-item-id="${belowId}"]`)!.getBoundingClientRect();
      const x = handle.left + handle.width / 2;
      const y = handle.top + handle.height / 2;
      return { x, y, height: handle.height, hit: !!document.elementFromPoint(x, y)?.closest('.drag-handle'), belowBottom: below.bottom };
    }, [SECOND.id, SAMPLE.pinned.id]);
  // Wait for the new row's entry animation to settle.
  await expect.poll(async () => (await geometry()).hit).toBe(true);
  const at = await geometry();
  expect(at.height).toBeGreaterThan(10);

  await resetCalls(browser);
  await browser.mouse.move(at.x, at.y);
  await browser.mouse.down();
  for (let y = at.y; y <= at.belowBottom + 10; y += 8) await browser.mouse.move(at.x, y);
  await browser.mouse.up();

  await expect.poll(pinnedOrder).toEqual([SAMPLE.pinned.id, SECOND.id]);
  await expect.poll(() => callsTo(browser, 'update_pinned_order')).toEqual([
    expect.objectContaining({ args: { orders: [[SAMPLE.pinned.id, 2], [SECOND.id, 1]] } }),
  ]);
  expect(await callsTo(browser, 'start_native_drag')).toEqual([]);
  expect(await callsTo(browser, 'copy_to_clipboard')).toEqual([]);
});

test('表情包视图：渲染表情网格', async ({ app, screen }) => {
  await app.open('/?view=emoji');
  await expect(screen.getByText('表情包')).toBeVisible();
  await expect(screen.getByText('😀').first()).toBeVisible();
});

test('局域网互传视图：加载并显示聊天记录', async ({ app, screen }) => {
  await app.open('/?view=transfer');
  await expect(screen.getByText('局域网互传')).toBeVisible();
  await expect(screen.getByText('手机发来的一段文字：会议纪要已整理好。')).toBeVisible();
});

// ?crash=1 injects an image record with content=null; ClipboardItem throws on
// it. This checks the safety net, not the record handling: the window must
// show the ErrorBoundary fallback with a working reload, never go blank.
test('渲染崩溃：ErrorBoundary 显示兜底界面和重新加载按钮', async ({ app, screen, browser }) => {
  await app.open('/?crash=1');
  const alert = screen.getByRole('alert');
  await expect(alert.getByText('界面异常')).toBeVisible();
  await expect(alert.getByRole('button', '重新加载')).toBeVisible();
  // The crash is the point of this test; keep afterEach strict for the rest.
  await clearPageErrors(browser);
});

// The window is a transparent square; only the rounded shell may paint. A
// background on html or body fills the square, and macOS then draws the
// window's edge around it: black corners outside the rounded ones.
test('每个主题：圆角外面不画底色', async ({ app, screen, browser }) => {
  await app.open('/');
  await expect(screen.getByRole('main').getByText(SAMPLE.chat.text)).toBeVisible();
  const themes = ['sticky-note', 'acrylic', 'mica', 'macos', 'paper', 'ink', 'terminal', 'receipt', 'retro'];
  const painted = await browser.evaluate((names: string[]) => {
    const keep = document.body.className;
    const found: string[] = [];
    for (const name of names) {
      document.body.className = `${keep.replace(/theme-\S+/g, '')} theme-${name}`;
      for (const element of [document.documentElement, document.body]) {
        const { backgroundColor, backgroundImage } = getComputedStyle(element);
        if (backgroundImage !== 'none' || !/^(transparent|rgba\(0, 0, 0, 0\))$/.test(backgroundColor)) {
          found.push(`${name} ${element.tagName}: ${backgroundColor} ${backgroundImage}`);
        }
      }
    }
    document.body.className = keep;
    return found;
  }, themes);
  expect(painted).toEqual([]);
});

// The Windows mouse hook takes the wheel over unless the page reports it.
test('Windows：滚轮到了页面就报告，连续滚动不刷屏', async ({ app, screen, browser }) => {
  await browser.addInitScript(() => {
    Object.defineProperty(navigator, 'userAgent', { get: () => 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/140.0.0.0' });
    Object.defineProperty(navigator, 'platform', { get: () => 'Win32' });
  });
  await app.open('/');
  await expect(screen.getByRole('main').getByText(SAMPLE.chat.text)).toBeVisible();
  const reports = async () => (await callsTo(browser, 'wheel_reached_page')).length;
  expect(await reports()).toBe(0);
  const wheel = () =>
    browser.evaluate(() => {
      for (let i = 0; i < 10; i++) document.querySelector('main')!.dispatchEvent(new WheelEvent('wheel', { deltaY: 40, bubbles: true }));
    });
  await wheel();
  await expect.poll(reports).toBe(1);
  await sleep(600);
  await wheel();
  await expect.poll(reports).toBe(2);
});
