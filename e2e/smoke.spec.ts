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

const name = (path: string) => path.replace(/^\//, '').replace(/\//g, '_') || 'home';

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
    for (const path of adminPages) {
      await visit(admin, adminProblems, path, theme, `${dir}/admin-${name(path)}.png`);
    }

    // A visitor who is not logged in, so server-side rendering is used.
    const visitor = await browser.newPage();
    const visitorProblems = watch(visitor);
    for (const path of [...publicPages, article]) {
      await visit(visitor, visitorProblems, path, theme, `${dir}/visitor-${name(path)}.png`);
    }
    await admin.close();
    await visitor.close();
  });
}

/** Sends a change as the browser would, with the administrator's login. */
async function change(page: Page, path: string, body: object) {
  const response = await page.request.post(path, {
    data: body,
    headers: { 'x-inertia': 'true', 'x-inertia-version': '' },
    maxRedirects: 0,
  });
  expect(response.status(), path).toBeLessThan(400);
}

for (const theme of themes) {
  test(`content administration works with the ${theme} theme`, async ({ browser }, info) => {
    expect(password, 'set ADMIN_PASSWORD').not.toBe('');
    const dir = `screenshots/${info.project.name}/${theme}`;
    // The site is shared by all tests, so this one finds its own content by this word.
    const tag = `zz${info.project.name.replace(/\W/g, '')}${theme}`;
    const admin = await browser.newPage();
    const problems = watch(admin);
    await logIn(admin);
    await chooseTheme(admin, theme);
    problems.length = 0;

    // More than a page of content, so there is a page 2.
    for (let index = 1; index <= 53; index++) {
      const title = `${index % 2 ? 'Apple' : 'Pear'} story ${String(index).padStart(2, '0')} ${tag}`;
      await change(admin, '/node/add/article', { title, state: 'published', alias: '', fields: {} });
    }

    await visit(admin, problems, '/admin/content', theme, `${dir}/content-list.png`);
    await expect(admin.getByText(/^\d+ items$/)).toBeVisible();
    await visit(admin, problems, '/admin/content?page=2', theme, `${dir}/content-page-2.png`);
    await expect(admin.getByText(/Page 2 of \d+/)).toBeVisible();

    // Search and the type filter.
    await admin.goto('/admin/content');
    await admin.getByLabel('Title').fill(tag);
    await admin.getByLabel('Type').selectOption('article');
    await admin.getByRole('button', { name: 'Search' }).click();
    await expect(admin.getByText('53 items')).toBeVisible();
    await admin.screenshot({ path: `${dir}/content-search.png`, fullPage: true });

    // The bulk bar, and what it reports.
    await admin.getByLabel(new RegExp(`^Choose Apple story 53 ${tag}`)).check();
    await admin.getByLabel(new RegExp(`^Choose Apple story 51 ${tag}`)).check();
    await expect(admin.getByText('2 chosen')).toBeVisible();
    await admin.screenshot({ path: `${dir}/content-bulk-bar.png`, fullPage: true });
    admin.once('dialog', (dialog) => dialog.accept());
    await admin.getByRole('button', { name: 'Delete', exact: true }).click();
    await expect(admin.getByText('2 items were deleted.')).toBeVisible();
    await admin.screenshot({ path: `${dir}/content-bulk-report.png`, fullPage: true });

    // A content type and a vocabulary that nothing uses can be deleted; ones in use say why.
    await change(admin, '/admin/types', { id: tag, label: 'Spare', workflow: null, fields: [] });
    await change(admin, '/admin/taxonomy', { id: tag, label: 'Spare' });
    await change(admin, `/admin/taxonomy/${tag}`, { name: 'One' });

    await admin.goto('/admin/types/article');
    await admin.getByRole('button', { name: 'Delete content type' }).scrollIntoViewIfNeeded();
    admin.once('dialog', (dialog) => dialog.accept());
    await admin.getByRole('button', { name: 'Delete content type' }).click();
    await expect(admin.getByRole('alert').filter({ hasText: 'in use' }).first()).toBeVisible();
    await admin.screenshot({ path: `${dir}/type-delete-refused.png`, fullPage: true });

    await admin.goto(`/admin/taxonomy/${tag}`);
    admin.once('dialog', (dialog) => dialog.accept());
    await admin.getByRole('button', { name: 'Delete vocabulary' }).click();
    await expect(admin.getByRole('alert').filter({ hasText: '1 term' }).first()).toBeVisible();
    await admin.screenshot({ path: `${dir}/vocabulary-delete-refused.png`, fullPage: true });

    await admin.goto(`/admin/types/${tag}`);
    await admin.screenshot({ path: `${dir}/type-delete-button.png`, fullPage: true });
    admin.once('dialog', (dialog) => dialog.accept());
    await admin.getByRole('button', { name: 'Delete content type' }).click();
    await expect(admin).toHaveURL(/\/admin\/types$/);
    await admin.screenshot({ path: `${dir}/types-after-delete.png`, fullPage: true });
    await admin.close();
  });
}
