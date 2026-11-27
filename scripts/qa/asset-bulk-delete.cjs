// Production-build browser regression with intercepted requests and disposable media.
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const path = require('node:path');
const { chromium } = require(process.env.PLAYWRIGHT_PATH || 'playwright');

const origin = 'http://spielberg.test';
const dist = path.resolve(__dirname, '../../dist');
const project = { id: 'media-qa', name: '素材删除测试', path: '/fixture', updated_at: '刚刚' };
const mediaName = id => `素材-${String(id).padStart(2, '0')}.png`;
const staleReason = '素材引用已变化，请重新确认';
const coverUsage = { kind: 'episode', target_id: 1, title: '第一集', episode_id: 1, episode_title: '第一集', purpose: '剧集封面' };
const clipUsage = { kind: 'clip', target_id: 7, title: '主要片段', episode_id: 1, episode_title: '第一集', purpose: '片段参考图' };
const editUsage = { kind: 'edit', target_id: 0, edit_id: 'edit-fixture', title: '预告剪辑', purpose: '剪辑素材' };
const activeFailure = '测试记录暂时无法更新';
const purgeFailure = '测试文件暂时无法永久删除';
const sortIds = payload => ({ ...payload, ids: [...payload.ids].sort((a, b) => a - b) });

async function main() {
  await fs.access(path.join(dist, 'index.html'));
  const browser = await chromium.launch({
    headless: true,
    executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH,
    args: process.env.PLAYWRIGHT_SINGLE_PROCESS ? ['--single-process'] : [],
  });

  let releasePurge;
  const purgeGate = new Promise(resolve => { releasePurge = resolve; });
  try {
    const page = await browser.newPage({ viewport: { width: 1420, height: 920 }, reducedMotion: 'reduce' });
    page.setDefaultTimeout(8000);
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    const batchCalls = [];
    const usages = new Map([[29, [coverUsage]], [32, [editUsage]]]);
    const revisions = { media: 0, assets: 0, episodes: 0, settings: 0, prompts: 0, jobs: 0 };
    const media = Array.from({ length: 32 }, (_, index) => ({
      id: index + 1,
      name: mediaName(index + 1),
      path: '/fixture/image.png',
      kind: 'image',
      created_at: '1789990000',
      deleted_at: index >= 29 ? '1' : null,
      usage_count: usages.get(index + 1)?.length || 0,
    }));
    const snapshot = () => ({
      project, assets: [], media: media.filter(item => !item.deleted_at), episodes: [], prompts: [], settings: {}, revisions,
    });
    let failPurge = true;

    await page.route('**/*', async route => {
      const request = route.request();
      const url = new URL(request.url());
      if (url.origin !== origin) return route.abort();
      const { pathname, searchParams } = url;
      const ok = data => route.fulfill({ json: { data } });

      if (!pathname.startsWith('/api/v1/')) {
        const resource = pathname === '/' ? 'index.html' : pathname === '/media' ? 'spielberg-logo-s.png' : pathname;
        try { return await route.fulfill({ path: path.join(dist, resource) }); }
        catch { return route.fulfill({ status: 404 }); }
      }
      if (pathname === '/api/v1/projects') return ok([project]);
      if (pathname === '/api/v1/actions/project' || pathname === '/api/v1/actions/project/changes') return ok(snapshot());
      if (pathname === '/api/v1/actions/tasks') return ok({ items: [], has_more: false });
      if (pathname === '/api/v1/actions/media/thumbnail') return ok({ path: '/fixture/image.png' });
      if (pathname === `/api/v1/projects/${project.id}/media` && request.method() === 'GET') {
        const usage = searchParams.get('usage');
        const query = searchParams.get('query').toLowerCase();
        const kind = searchParams.get('kind');
        const limit = Number(searchParams.get('limit'));
        const offset = (Number(searchParams.get('page')) - 1) * limit;
        const items = [...media].reverse().filter(item => {
          if ((usage === 'trash') !== Boolean(item.deleted_at)) return false;
          if ((usage === 'used' && !item.usage_count) || (usage === 'unused' && item.usage_count)) return false;
          return (kind === 'all' || item.kind === kind) && item.name.toLowerCase().includes(query);
        });
        return ok({ items: items.slice(offset, offset + limit), total: items.length });
      }
      if (pathname === '/api/v1/actions/media/delete-impact') {
        assert.equal(request.method(), 'POST');
        const { ids, project_id } = request.postDataJSON();
        assert.equal(project_id, project.id);
        return ok({ items: ids.map(id => ({ id, uses: usages.get(id) || [] })) });
      }
      if (pathname === '/api/v1/actions/media/batch-delete') {
        assert.equal(request.method(), 'POST');
        const payload = request.postDataJSON();
        batchCalls.push(payload);
        if (batchCalls.length === 1) {
          // Another client used the off-page item between review and deletion.
          media.find(item => item.id === 2).usage_count = 1;
          usages.set(2, [clipUsage]);
          revisions.assets++;
        }
        if (payload.permanent && failPurge) await purgeGate;
        const items = payload.ids.map(id => {
          const index = media.findIndex(item => item.id === id);
          const item = media[index];
          if (!item || payload.permanent !== Boolean(item.deleted_at)) {
            return { id, status: 'skipped', error: '素材状态已变化' };
          }
          assert.equal(payload.detach_references, true);
          if (JSON.stringify(payload.expected_usages[id]) !== JSON.stringify(usages.get(id) || [])) {
            return { id, status: 'failed', error: staleReason };
          }
          if (!payload.permanent && id === 3) return { id, status: 'failed', error: activeFailure };
          if (payload.permanent && id === 31 && failPurge) return { id, status: 'failed', error: purgeFailure };
          usages.delete(id);
          item.usage_count = 0;
          if (payload.permanent) media.splice(index, 1);
          else item.deleted_at = '1';
          revisions.media++;
          return { id, status: 'deleted' };
        });
        return ok({ items });
      }
      if (pathname.includes('/media') && request.method() === 'DELETE') {
        return route.fulfill({ status: 405, json: { error: '界面应使用按项返回结果的删除接口' } });
      }
      return ok(null);
    });

    const button = name => page.getByRole('button', { name, exact: true });
    const card = id => page.locator('.library-card').filter({ hasText: mediaName(id) });
    const checkbox = id => card(id).getByRole('checkbox');
    const aside = page.locator('.asset-batch-toolbar');
    const selectionCount = count => aside.getByText(`已选 ${count} 项`, { exact: true }).waitFor();
    const dialog = title => page.getByRole('dialog', { name: title, exact: true });
    const dialogButton = (title, name) => dialog(title).getByRole('button', { name, exact: true });
    const selectStatus = async name => {
      await page.getByLabel('使用状态', { exact: true }).click();
      await page.getByRole('option', { name, exact: true }).click();
      await page.locator('.asset-library[aria-busy="false"]').waitFor();
    };

    await page.goto(origin);
    await page.getByRole('menuitem', { name: '素材库', exact: true }).click();
    await card(29).waitFor();
    await button('多选').click();
    assert.equal(await checkbox(29).isDisabled(), false, 'Referenced media can be selected');
    await page.getByText('全选本页', { exact: true }).click();
    await selectionCount(24);
    assert.equal(await checkbox(29).isChecked(), true, 'Select all includes referenced media');
    await button('清空选择').click();
    await selectionCount(0);

    await card(28).locator('.library-thumbnail').click();
    await selectionCount(1);
    assert.equal(await page.getByRole('dialog').count(), 0, 'The thumbnail selects in multi-select mode');
    await checkbox(29).check();
    await page.locator('.asset-pagination').getByText('2', { exact: true }).click();
    await checkbox(1).check();
    await checkbox(2).check();
    await checkbox(3).check();
    await selectionCount(5);

    const search = page.getByPlaceholder('搜索素材名称');
    await search.fill(mediaName(28));
    await card(28).waitFor();
    await selectStatus('未使用');
    await selectionCount(5);
    assert.equal(await checkbox(28).isChecked(), true);
    await button('批量删除').click();
    const initialTitle = '将 5 项素材移入回收站？';
    for (const id of [1, 2, 3, 28, 29]) await dialog(initialTitle).getByText(mediaName(id), { exact: true }).waitFor();
    await dialog(initialTitle).getByRole('list', { name: `「${mediaName(29)}」的用途` }).getByText('剧集封面').waitFor();
    await dialog(initialTitle).getByText('确认后将解除下列引用。恢复素材文件后需重新设置用途。').waitFor();
    await dialogButton(initialTitle, `取消选择 ${mediaName(1)}`).click();
    const activeTitle = '将 4 项素材移入回收站？';
    await dialog(activeTitle).waitFor();
    assert.equal(await dialog(activeTitle).getByText(mediaName(1), { exact: true }).count(), 0);
    assert.equal(await dialog(activeTitle).evaluate(element => element.contains(document.activeElement)), true,
      'Removing a reviewed selection keeps keyboard focus in the dialog');
    await page.keyboard.press('Escape');
    await dialog(activeTitle).waitFor({ state: 'hidden' });
    assert.deepEqual(batchCalls, [], 'Dismissing review sends no mutation');
    await selectionCount(4);

    await button('批量删除').click();
    const requestStarted = page.waitForRequest(request => new URL(request.url()).pathname === '/api/v1/actions/media/batch-delete');
    await dialogButton(activeTitle, '解除引用并移入回收站').click();
    const pending = await requestStarted;
    assert.deepEqual(sortIds(pending.postDataJSON()), {
      project_id: project.id, ids: [2, 3, 28, 29], permanent: false, detach_references: true,
      expected_usages: { 2: [], 3: [], 28: [], 29: [coverUsage] },
    });
    await page.getByText(staleReason, { exact: false }).first().waitFor();
    await page.getByText(activeFailure, { exact: false }).first().waitFor();
    await page.getByText(mediaName(2), { exact: false }).first().waitFor();
    await page.getByText(mediaName(3), { exact: false }).first().waitFor();
    await selectionCount(2);
    await page.getByRole('list', { name: `「${mediaName(2)}」的用途` }).getByText('片段参考图').waitFor();
    assert.equal(media.find(item => item.id === 28).deleted_at, '1', 'A stale item does not block another deletion');
    assert.equal(media.find(item => item.id === 29).deleted_at, '1', 'Reviewed uses are detached and the file is moved to trash');
    assert.equal(usages.has(29), false);
    assert.equal(media.find(item => item.id === 2).deleted_at, null, 'A newly referenced item stays active');
    assert.equal(media.find(item => item.id === 1).deleted_at, null, 'An item removed from review stays active');
    await page.getByRole('dialog').getByRole('button', { name: '关闭', exact: true }).click();
    await page.getByRole('dialog').waitFor({ state: 'hidden' });

    await search.fill('');
    await card(27).waitFor();
    await selectStatus('回收站');
    await card(32).waitFor();
    await selectionCount(0);
    assert.equal(await checkbox(32).isDisabled(), false, 'Referenced trash media can be selected');
    await page.getByText('全选本页', { exact: true }).click();
    await selectionCount(5);
    assert.equal(await checkbox(32).isChecked(), true, 'Select all includes referenced trash media');
    await button('清空选择').click();
    await checkbox(30).check();
    await checkbox(31).check();
    await checkbox(32).check();
    await button('批量永久删除').click();
    const purgeTitle = '永久删除 3 项素材？';
    const purgeStarted = page.waitForRequest(request => new URL(request.url()).pathname === '/api/v1/actions/media/batch-delete');
    await dialog(purgeTitle).getByRole('list', { name: `「${mediaName(32)}」的用途` }).getByText('剪辑素材').waitFor();
    await dialogButton(purgeTitle, '解除引用并永久删除').click();
    await purgeStarted;
    assert.equal(await dialogButton(purgeTitle, '取消').isDisabled(), true, 'Cancel is disabled once the purge starts');
    // Send Escape from within the focus lock even when all actions are disabled.
    await dialog(purgeTitle).evaluate(element => { element.tabIndex = -1; element.focus(); });
    await page.keyboard.press('Escape');
    const closedWhilePending = await dialog(purgeTitle).waitFor({ state: 'hidden', timeout: 600 }).then(() => true, () => false);
    assert.equal(closedWhilePending, false, 'Escape cannot dismiss a running purge');
    releasePurge();
    await page.getByText(purgeFailure, { exact: false }).first().waitFor();
    await card(30).waitFor({ state: 'hidden' });
    await card(32).waitFor({ state: 'hidden' });
    await selectionCount(1);
    assert.equal(await checkbox(31).isChecked(), true, 'Purge failures remain selected for retry');
    await page.getByRole('dialog').getByRole('button', { name: '关闭', exact: true }).click();
    await page.getByRole('dialog').waitFor({ state: 'hidden' });

    failPurge = false;
    await button('批量永久删除').click();
    await dialogButton('永久删除 1 项素材？', '永久删除').click();
    await card(31).waitFor({ state: 'hidden' });
    await selectionCount(0);
    assert.deepEqual(batchCalls.slice(1).map(sortIds), [
      { project_id: project.id, ids: [30, 31, 32], permanent: true, detach_references: true,
        expected_usages: { 30: [], 31: [], 32: [editUsage] } },
      { project_id: project.id, ids: [31], permanent: true, detach_references: true, expected_usages: { 31: [] } },
    ]);

    await button('退出多选').click();
    await selectStatus('使用中');
    await card(2).getByRole('button', { name: `更多操作 ${mediaName(2)}`, exact: true }).click();
    await page.getByRole('menuitem', { name: '移入回收站', exact: true }).click();
    const singleTitle = '移入回收站？';
    await dialog(singleTitle).getByRole('list', { name: `「${mediaName(2)}」的用途` }).getByText('片段参考图').waitFor();
    await dialogButton(singleTitle, '解除引用并移入回收站').click();
    await card(2).waitFor({ state: 'hidden' });
    assert.equal(media.find(item => item.id === 2).deleted_at, '1', 'Single deletion permits reviewed used media');
    assert.equal(usages.has(2), false);
    assert.deepEqual(errors, []);
    console.log('PASS: single and batch used-media removal, reviewed usage snapshots, stale references, and permanent deletion retry');
  } finally {
    releasePurge();
    await browser.close();
  }
}

main().catch(error => { console.error(error); process.exitCode = 1; });
