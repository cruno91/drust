import { expect, test, type Page } from '@playwright/test';

// Opens every page with each theme, as a visitor and as the administrator,
// and fails on server errors, script errors and the wrong theme.
// Screenshots go to screenshots/<project>/<theme>/ for a person to look at.

const password = process.env.ADMIN_PASSWORD ?? '';
const themes = ['default', 'fjord'];

const publicPages = ['/', '/user/login', '/user/register', '/user/password'];
const adminPages = [
  '/admin/content',
  '/node/add',
  '/node/add/article',
  '/admin/types',
  '/admin/types/article',
  '/admin/workflows',
  '/admin/workflows/editorial',
  '/admin/taxonomy',
  '/admin/views',
  '/admin/media',
  '/admin/media/styles',
  '/admin/menus',
  '/admin/blocks',
  '/admin/site',
  '/admin/people',
  '/admin/people/settings',
  '/admin/permissions',
  '/admin/reports/logs',
  '/admin/reports/status',
  '/user/account',
];

/** Collects what goes wrong in the browser while the page is open. */
function watch(page: Page): string[] {
  const problems: string[] = [];
  page.on('pageerror', (error) => problems.push(`script error: ${error.message}`));
  page.on('console', (message) => {
    if (message.type() === 'error') problems.push(`console: ${message.text()}`);
    if (/hydrat/i.test(message.text())) problems.push(`hydration: ${message.text()}`);
  });
  return problems;
}

async function logIn(page: Page) {
  await page.goto('/user/login');
  await page.getByLabel('Name or email address').fill('admin');
  await page.getByLabel('Password').fill(password);
  await page.getByRole('button', { name: 'Log in' }).click();
  await expect(page).not.toHaveURL(/\/user\/login/);
}

async function chooseTheme(page: Page, theme: string) {
  await page.goto('/admin/site');
  await page.getByLabel('Theme for the site').selectOption(theme);
  await page.getByLabel('Theme for administration pages').selectOption(theme);
  await page.getByRole('button', { name: /save/i }).click();
  await page.waitForLoadState('networkidle');
}

/** Lets visitors register, so the registration page exists. */
async function openRegistration(page: Page) {
  await page.goto('/admin/people/settings');
  await page.locator('input[name=registration]').nth(1).check();
  await page.getByRole('button', { name: 'Save' }).click();
  await page.waitForLoadState('networkidle');
}

/** Adds an article and returns the address of its page. */
async function addArticle(page: Page, title: string): Promise<string> {
  await page.goto('/node/add/article');
  await page.getByLabel('Title').fill(title);
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page).not.toHaveURL(/\/node\/add/);
  return new URL(page.url()).pathname;
}

async function visit(page: Page, problems: string[], path: string, theme: string, shot: string) {
  const response = await page.goto(path);
  expect(response?.status(), path).toBeLessThan(400);
  await page.waitForLoadState('networkidle');
  await expect(page.locator('html'), path).toHaveAttribute('data-theme', theme);
  await page.screenshot({ path: shot, fullPage: true });
  expect(problems, path).toEqual([]);
}

const name = (path: string) =>
  path.replace(/^\//, '').replace(/[/?=&]/g, '_') || 'home';

/** Makes a list of articles at /stories with filters that visitors choose. */
async function addStories(page: Page) {
  // The site is shared by all the runs.
  if ((await page.request.get('/stories')).status() !== 404) return;
  const view = {
    id: 'stories',
    label: 'Stories',
    path: '/stories',
    permission: null,
    content_type: 'article',
    filters: [],
    sort: { by: 'title', descending: false },
    page_size: 10,
    exposed: [{ key: 'q', label: 'Search', kind: { type: 'keywords' } }],
  };
  const response = await page.request.post('/admin/views', {
    data: { original: null, changed: view },
    headers: { 'x-inertia': 'true' },
    maxRedirects: 0,
  });
  expect(response.status()).toBeLessThan(400);
}

for (const theme of themes) {
  test(`every page works with the ${theme} theme`, async ({ browser }, info) => {
    expect(password, 'set ADMIN_PASSWORD').not.toBe('');
    const dir = `screenshots/${info.project.name}/${theme}`;

    const admin = await browser.newPage();
    const adminProblems = watch(admin);
    await logIn(admin);
    await chooseTheme(admin, theme);
    await openRegistration(admin);
    const article = await addArticle(admin, `A page in the ${theme} theme`);
    await addStories(admin);
    for (const path of adminPages) {
      await visit(admin, adminProblems, path, theme, `${dir}/admin-${name(path)}.png`);
    }

    // A visitor who is not logged in, so server-side rendering is used.
    const visitor = await browser.newPage();
    const visitorProblems = watch(visitor);
    const found = ['/search', '/search?q=theme', '/search?q=nothingmatchesthis'];
    const stories = ['/stories', '/stories?q=theme', '/stories?q=nothingmatchesthis'];
    for (const path of [...publicPages, article, ...found, ...stories]) {
      await visit(visitor, visitorProblems, path, theme, `${dir}/visitor-${name(path)}.png`);
    }
    await admin.close();
    await visitor.close();
  });
}
