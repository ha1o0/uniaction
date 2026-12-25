import { test, expect } from '@playwright/test';
function fixture() {
  const accounts = ['Personal', 'Acme Team'].map((name, i) => ({ id: 'a' + i, provider: 'github', name, username: i ? 'acme' : 'sidney', baseUrl: 'https://api.github.com', status: 'healthy', secretRef: 'fixture', authType: 'pat' }));
  const projects = accounts.map((a, i) => ({ id: 'p' + i, accountId: a.id, externalId: String(i), fullName: i ? 'acme/design-system' : 'sidney/uniaction', defaultBranch: 'main', enabled: true }));
  const statuses = ['running', 'success', 'failed', 'success', 'queued', 'success'];
  const titles = ['feat: add release workflow and artifact signing', 'Build & test · Windows, macOS, Linux', 'fix: resolve dependency conflict in desktop build', 'chore: update component tokens', 'Deploy preview · documentation', 'Release v0.1.0'];
  const runs = statuses.map((status, i) => ({ id: 'r' + i, externalId: String(384 + i), sourceType: 'remote', provider: 'github', accountId: 'a' + (i % 2), projectId: 'p' + (i % 2), projectName: projects[i % 2].fullName, title: titles[i], branch: i % 2 ? 'main' : 'feat/release-hub', commitSha: 'e5a8c4f8caba', status, startedAt: new Date(Date.now() - i * 3600000 - 55000).toISOString(), durationMs: 145000, logRef: 'r' + i }));
  const artifacts = [{ id: 'artifact1', runId: 'r2', name: 'Uniaction_0.1.0_x64-setup.zip', projectId: 'p0', projectName: 'sidney/uniaction', kind: 'archive', sizeBytes: 7340032, sha256: '', origin: 'remote', createdAt: new Date().toISOString() }];
  return { accounts, projects, runs, artifacts, localTasks: [], targets: [], notificationRules: [], approvals: [], events: [{ id: 'e1', kind: 'artifact', level: 'success', title: '构建产物已准备就绪', detail: 'Uniaction_0.1.0_x64-setup.zip', createdAt: new Date().toISOString() }], preferences: { theme: 'light', pollIntervalSeconds: 30, closeToTray: true, autostart: false, mcpEnabled: false, mcpAllowWrites: false, webEnabled: false } };
}
test.beforeEach(async ({ page }) => {
  const data = fixture();
  await page.route('**/api/execute', async route => {
    const { operation, args } = route.request().postDataJSON(); let result: unknown = null;
    if (operation === 'snapshot') result = data;
    if (operation === 'refresh') result = { accounts: 2, runs: 6, errors: [] };
    if (operation === 'save_preferences') { data.preferences = args.preferences; result = data.preferences; }
    if (operation === 'list_workflows') result = [{ id: '42', name: 'Desktop build', path: '.github/workflows/build.yml' }];
    if (operation === 'logs') result = args.after ? [] : Array.from({ length: 12000 }, (_, i) => ({ seq: i + 1, text: i === 100 ? 'error: dependency compilation failed' : 'Compiling workspace crate #' + i, stream: 'stdout' }));
    await route.fulfill({ json: { result } });
  });
  await page.goto('/');
});
test('aggregates accounts, filters runs and uses virtual logs', async ({ page }) => {
  await expect(page.getByRole('heading', { name: '构建总览' })).toBeVisible();
  await expect(page.getByRole('row', { name: /查看构建/ })).toHaveCount(6);
  await page.getByLabel('按账号筛选').selectOption('a1');
  await expect(page.getByRole('row', { name: /查看构建/ })).toHaveCount(3);
  await page.getByLabel('按账号筛选').selectOption('all');
  await page.getByRole('button', { name: '已失败' }).click();
  await expect(page.getByRole('row', { name: /查看构建/ })).toHaveCount(1);
  await page.getByRole('row', { name: /查看构建/ }).click();
  await expect(page.getByRole('dialog')).toBeVisible();
  await expect(page.locator('.log-line').first()).toBeVisible();
  expect(await page.locator('.log-line').count()).toBeLessThan(150);
  await page.getByRole('button', { name: /行错误 · 定位/ }).click();
  await expect(page.locator('.log-error')).toContainText('dependency compilation failed');
});
test('requires explicit default branch confirmation before triggering', async ({ page }) => {
  await page.getByRole('button', { name: '触发构建', exact: true }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByLabel('项目', { exact: true }).selectOption('p0');
  await expect(dialog.getByRole('button', { name: '触发构建' })).toBeDisabled();
  await dialog.getByRole('checkbox').check();
  await expect(dialog.getByRole('button', { name: '触发构建' })).toBeEnabled();
  await dialog.getByRole('button', { name: '触发构建' }).click();
  await expect(dialog).not.toBeVisible();
});
test('switches themes and views artifacts without errors', async ({ page }) => {
  const errors: string[] = []; page.on('pageerror', e => errors.push(e.message));
  await page.getByRole('button', { name: '产物中心', exact: true }).click();
  await expect(page.getByText('Uniaction_0.1.0_x64-setup.zip', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: '设置', exact: true }).click();
  await page.getByRole('button', { name: '外观与偏好' }).click();
  for (const name of ['Catppuccin', 'Tokyo Night', 'Nord', 'Gruvbox', 'Dark', 'Light']) {
    await page.getByRole('button', { name, exact: false }).filter({ has: page.locator('.theme-preview') }).click();
  }
  expect(errors).toEqual([]);
  await page.getByRole('button', { name: '构建总览', exact: true }).click();
  await page.screenshot({ path: 'test-results/builds-light.png', fullPage: true });
});

test('repository picker loads one page and searches only on explicit submit', async ({ page }) => {
  const data = fixture();
  data.projects[1].accountId = 'a0';
  const calls: { accountId: string; query: string; page: number; refresh: boolean }[] = [];
  const visited = new Set<string>();
  await page.route('**/api/execute', async route => {
    const { operation, args } = route.request().postDataJSON();
    if (operation === 'snapshot') return route.fulfill({ json: { result: data } });
    if (operation === 'set_project_enabled') {
      const project = data.projects.find(p => p.id === args.id)!; project.enabled = args.enabled;
      return route.fulfill({ json: { result: null } });
    }
    if (operation !== 'project_page') return route.fallback();
    calls.push(args);
    const key = JSON.stringify([args.accountId, args.query, args.page]);
    const fromCache = visited.has(key) && !args.refresh; visited.add(key);
    const items = args.query || args.page === 2 ? [data.projects[1]] : [data.projects[0]];
    return route.fulfill({ json: { result: { items, page: args.page, pageSize: 100, query: args.query, hasNext: !args.query && args.page === 1, total: null, fromCache, fetchedAt: '2026-12-23T08:00:00Z', notice: null } } });
  });
  await page.getByRole('button', { name: '设置', exact: true }).click();
  await page.getByRole('button', { name: '选择仓库' }).first().click();
  const dialog = page.getByRole('dialog', { name: '选择监控的项目' });
  await expect(dialog.getByText('sidney/uniaction', { exact: true })).toBeVisible();
  expect(calls).toHaveLength(1);
  await expect(dialog.getByRole('button', { name: '上一页' })).toBeDisabled();
  await dialog.getByRole('button', { name: '下一页' }).click();
  await expect(dialog.getByText('acme/design-system', { exact: true })).toBeVisible();
  expect(calls).toHaveLength(2);
  await dialog.getByRole('button', { name: '上一页' }).click();
  await expect(dialog.getByRole('status')).toContainText('本地缓存');
  const beforeTyping = calls.length;
  await dialog.getByRole('textbox', { name: '搜索仓库' }).fill('design');
  await page.waitForTimeout(400);
  expect(calls).toHaveLength(beforeTyping);
  await dialog.getByRole('button', { name: '搜索', exact: true }).click();
  await expect(dialog.getByText('acme/design-system', { exact: true })).toBeVisible();
  expect(calls.at(-1)).toMatchObject({ accountId: 'a0', query: 'design', page: 1 });
  await expect(dialog.getByRole('button', { name: '下一页' })).toBeDisabled();
  await dialog.getByRole('button', { name: '刷新当前仓库页' }).click();
  await expect.poll(() => calls.at(-1)?.refresh).toBe(true);
  await dialog.getByRole('button', { name: '完成' }).click();
  await page.getByRole('button', { name: '选择仓库' }).first().click();
  await expect(dialog.getByRole('status')).toContainText('本地缓存');
  await dialog.getByRole('switch', { name: '监控 sidney/uniaction' }).click();
  await expect(dialog.getByRole('switch', { name: '监控 sidney/uniaction' })).not.toBeChecked();
  await page.screenshot({ path: 'test-results/project-picker.png', fullPage: true });
});
