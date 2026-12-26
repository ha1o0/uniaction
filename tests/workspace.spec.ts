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
  const calls: { accountId: string; query: string; scope?: string; visibility?: string; sort?: string; page: number; refresh: boolean }[] = [];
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
    const key = JSON.stringify([args.accountId, args.scope, args.visibility, args.sort, args.query, args.page]);
    const fromCache = visited.has(key) && !args.refresh; visited.add(key);
    const items = args.query || args.page === 2 ? [data.projects[1]] : [data.projects[0]];
    return route.fulfill({ json: { result: { items, page: args.page, pageSize: 100, query: args.query, scope: args.scope, visibility: args.visibility, sort: args.sort, hasNext: !args.query && args.page === 1, total: null, fromCache, fetchedAt: '2026-12-23T08:00:00Z', notice: null } } });
  });
  await page.getByRole('button', { name: '设置', exact: true }).click();
  await page.getByRole('button', { name: '选择仓库' }).first().click();
  const dialog = page.getByRole('dialog', { name: '选择监控的项目' });
  await expect(dialog.getByText('sidney/uniaction', { exact: true })).toBeVisible();
  expect(calls).toHaveLength(1);
  expect(calls[0]).toMatchObject({ scope: 'all', visibility: 'all', sort: 'updated', page: 1 });
  await expect(dialog.getByRole('button', { name: '上一页' })).toBeDisabled();
  await dialog.getByRole('button', { name: '下一页' }).click();
  await expect(dialog.getByText('acme/design-system', { exact: true })).toBeVisible();
  expect(calls).toHaveLength(2);
  await dialog.getByRole('button', { name: '上一页' }).click();
  await expect(dialog.getByRole('status')).toContainText('本地缓存');
  await dialog.getByRole('button', { name: '我的', exact: true }).click();
  expect(calls.at(-1)).toMatchObject({ scope: 'owner', page: 1 });
  await dialog.getByRole('combobox', { name: '可见性' }).selectOption('private');
  expect(calls.at(-1)).toMatchObject({ scope: 'owner', visibility: 'private', page: 1 });
  await dialog.getByRole('combobox', { name: '排序方式' }).selectOption('pushed');
  expect(calls.at(-1)).toMatchObject({ scope: 'owner', visibility: 'private', sort: 'pushed', page: 1 });
  const beforeTyping = calls.length;
  await dialog.getByRole('textbox', { name: '搜索仓库' }).fill('design');
  await page.waitForTimeout(400);
  expect(calls).toHaveLength(beforeTyping);
  await dialog.getByRole('button', { name: '搜索', exact: true }).click();
  await expect(dialog.getByText('acme/design-system', { exact: true })).toBeVisible();
  expect(calls.at(-1)).toMatchObject({ accountId: 'a0', query: 'design', scope: 'owner', visibility: 'private', sort: 'pushed', page: 1 });
  await expect(dialog.getByRole('button', { name: '下一页' })).toBeDisabled();
  await dialog.getByRole('button', { name: '刷新当前仓库页' }).click();
  await expect.poll(() => calls.at(-1)?.refresh).toBe(true);
  await dialog.getByRole('button', { name: '重置', exact: true }).click();
  expect(calls.at(-1)).toMatchObject({ query: '', scope: 'all', visibility: 'all', sort: 'updated', page: 1 });
  await dialog.getByRole('button', { name: '完成' }).click();
  await page.getByRole('button', { name: '选择仓库' }).first().click();
  await expect(dialog.getByRole('status')).toContainText('本地缓存');
  await dialog.getByRole('switch', { name: '监控 sidney/uniaction' }).click();
  await expect(dialog.getByRole('switch', { name: '监控 sidney/uniaction' })).not.toBeChecked();
  await page.screenshot({ path: 'test-results/project-picker.png', fullPage: true });
});

test('pipeline matrix configures profiles, creates draft plans and inspects details', async ({ page }) => {
  const data = fixture() as ReturnType<typeof fixture> & { pipelines: { profiles: Record<string, unknown>[]; runners: Record<string, unknown>[]; runs: Record<string, unknown>[]; events: Record<string, unknown>[] } };
  data.pipelines = { profiles: [], runners: [], runs: [], events: [] };
  const sha = 'a'.repeat(40);
  await page.route('**/api/execute', async route => {
    const { operation, args } = route.request().postDataJSON();
    if (operation === 'snapshot') return route.fulfill({ json: { result: data } });
    if (operation === 'save_build_profile') {
      const profile = { ...args.profile, id: args.profile.id ?? 'pf-' + (data.pipelines.profiles.length + 1) };
      data.pipelines.profiles.push(profile);
      return route.fulfill({ json: { result: profile } });
    }
    if (operation === 'register_build_runner') {
      const runner = { id: 'rn-1', ...args.runner, disabled: false, recipes: [], lastSeenAt: null };
      data.pipelines.runners.push(runner);
      return route.fulfill({ json: { result: { runner, token: 'fixture-runner-token-once' } } });
    }
    if (operation === 'create_pipeline_plan') {
      const jobs = args.plan.profileIds.map((pid: string, idx: number) => {
        const p = data.pipelines.profiles.find(item => item.id === pid)!;
        return {
          id: 'job-' + idx, runId: 'pr-1', profileId: pid, profileSnapshot: p,
          kind: p.kind, platform: p.platform, sourceSha: sha,
          tag: args.plan.createTags ? `builds/${p.kind}/${args.plan.version}-${args.plan.buildNumber}/pr-1/${p.platform}` : '',
          status: 'held', attempt: 1, error: '', dependencies: [],
        };
      });
      const run = {
        id: 'pr-1', requestId: args.plan.requestId, mode: args.plan.mode,
        version: args.plan.version, buildNumber: args.plan.buildNumber,
        createTags: args.plan.createTags, status: 'draft', actor: 'local',
        createdAt: new Date().toISOString(), jobs, events: [],
      };
      data.pipelines.runs.unshift(run);
      return route.fulfill({ json: { result: run } });
    }
    if (operation === 'pipeline_detail') return route.fulfill({ json: { result: data.pipelines.runs.find(r => r.id === args.id) } });
    if (operation === 'pipeline_logs') return route.fulfill({ json: { result: [] } });
    if (operation === 'agent_server_status') return route.fulfill({ json: { result: { enabled: false, port: 19422, urls: [] } } });
    return route.fallback();
  });

  await page.getByRole('button', { name: '构建矩阵', exact: true }).click();
  await expect(page.getByRole('heading', { name: '构建矩阵' })).toBeVisible();
  await page.getByRole('button', { name: '配置配方' }).click();
  await page.getByRole('button', { name: '添加配方' }).click();
  const pfDialog = page.getByRole('dialog', { name: '添加配方' });
  await pfDialog.getByLabel('配方名称').fill('macOS App');
  await pfDialog.getByLabel('关联项目').selectOption('p0');
  await pfDialog.getByLabel('本机配方标识').fill('app-macos');
  await pfDialog.getByRole('button', { name: '保存' }).click();
  await expect(page.getByText('macOS App', { exact: true })).toBeVisible();

  await page.getByRole('button', { name: '注册执行器' }).click();
  const rnDialog = page.getByRole('dialog', { name: '注册执行器' });
  await rnDialog.getByLabel('机器名称').fill('Studio Mac');
  await rnDialog.getByRole('button', { name: '注册' }).click();
  await expect(rnDialog.getByLabel('执行器令牌')).toHaveValue('fixture-runner-token-once');
  await rnDialog.getByRole('button', { name: '完成' }).click();

  await page.getByRole('button', { name: '平台总览' }).click();
  await expect(page.getByRole('heading', { name: 'macOS' })).toBeVisible();
  await page.getByRole('button', { name: '新建构建计划' }).click();
  const planDialog = page.getByRole('dialog', { name: '新建构建计划' });
  await planDialog.getByLabel('版本号').fill('1.2.3');
  await planDialog.getByLabel('构建号').fill('42');
  await planDialog.getByRole('checkbox', { name: /macOS App/ }).check();
  await planDialog.getByRole('button', { name: '生成构建计划' }).click();

  const detail = page.getByRole('dialog', { name: '构建计划 v1.2.3+42' });
  await expect(detail).toBeVisible();
  await detail.getByRole('button', { name: '来源与依赖' }).click();
  await expect(detail.getByText(sha)).toBeVisible();
  await page.screenshot({ path: 'test-results/pipeline-matrix.png', fullPage: true });
});

test('pipeline artifacts open deploy dialog and remote artifacts render external open link', async ({ page }) => {
  const data = fixture() as ReturnType<typeof fixture> & { pipelines: { profiles: Record<string, unknown>[]; runners: Record<string, unknown>[]; runs: Record<string, unknown>[]; events: Record<string, unknown>[] } };
  const profile = {
    id: 'pf-mac', accountId: 'a0', projectId: 'p0', name: 'macOS App', kind: 'app',
    platform: 'macos', repository: 'sidney/uniaction', defaultRef: 'main',
    executor: 'agent', runnerLabel: 'mac-local', recipeKey: 'app-macos', enabled: true,
  };
  const run = {
    id: 'pr-pub', requestId: 'req-pub', mode: 'app', version: '2.0.0', buildNumber: '9',
    createTags: false, status: 'succeeded', actor: 'local', createdAt: new Date().toISOString(),
    jobs: [{
      id: 'job-mac', runId: 'pr-pub', profileId: 'pf-mac', profileSnapshot: profile,
      kind: 'app', platform: 'macos', sourceSha: 'b'.repeat(40), tag: '',
      status: 'succeeded', attempt: 1, error: '', dependencies: [],
    }],
    events: [],
  };
  data.pipelines = { profiles: [profile], runners: [], runs: [run], events: [] };
  data.artifacts.push(
    {
      id: 'art-local-pkg', runId: undefined as unknown as string, name: 'Demo-2.0.0.dmg',
      projectId: 'p0', projectName: 'sidney/uniaction', kind: 'installer', sizeBytes: 1024,
      sha256: 'c'.repeat(64), origin: 'local', localPath: '/tmp/Demo-2.0.0.dmg',
      createdAt: new Date().toISOString(),
      jobId: 'job-mac', attempt: 1, role: 'package', platform: 'macos', storageState: 'local', stored: true,
    } as typeof data.artifacts[number],
    {
      id: 'art-remote-gh', runId: undefined as unknown as string, name: 'Demo-2.0.0.AppImage',
      projectId: 'p0', projectName: 'sidney/uniaction', kind: 'installer', sizeBytes: 2048,
      sha256: 'd'.repeat(64), origin: 'remote',
      createdAt: new Date().toISOString(),
      externalUrl: 'https://github.com/sidney/uniaction/actions/runs/1/artifacts/2',
      role: 'package', platform: 'linux', storageState: 'remote', stored: false,
    } as typeof data.artifacts[number],
  );
  await page.route('**/api/execute', async route => {
    const { operation, args } = route.request().postDataJSON();
    if (operation === 'snapshot') return route.fulfill({ json: { result: data } });
    if (operation === 'pipeline_detail') return route.fulfill({ json: { result: data.pipelines.runs.find(r => r.id === args.id) } });
    if (operation === 'pipeline_logs') return route.fulfill({ json: { result: [] } });
    if (operation === 'agent_server_status') return route.fulfill({ json: { result: { enabled: false, port: 19422, urls: [] } } });
    return route.fallback();
  });

  await page.getByRole('button', { name: '产物中心', exact: true }).click();
  await expect(page.getByText('Demo-2.0.0.dmg', { exact: true })).toBeVisible();
  await expect(page.getByText('Demo-2.0.0.AppImage', { exact: true })).toBeVisible();
  await expect(page.getByRole('row', { name: /Demo-2\.0\.0\.AppImage/ }).getByRole('button', { name: '打开' })).toBeVisible();

  await page.getByRole('button', { name: '构建矩阵', exact: true }).click();
  await page.getByRole('button', { name: '构建记录' }).click();
  await page.getByRole('row', { name: /v2\.0\.0\+9/ }).click();
  const detail = page.getByRole('dialog', { name: '构建计划 v2.0.0+9' });
  await detail.getByRole('button', { name: '来源与依赖' }).click();
  await detail.getByRole('button', { name: '发布' }).click();
  await expect(page.getByRole('dialog', { name: '发布构建产物' })).toBeVisible();
});
