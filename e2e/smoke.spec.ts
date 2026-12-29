import { createHmac } from 'node:crypto';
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
  '/admin/people/sso',
  '/admin/permissions',
  '/admin/reports/logs',
  '/admin/reports/status',
  '/user/account',
  '/user/account/two-factor',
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

/** The code that an authenticator app shows for a base32 secret, `ahead` steps from now. */
function totp(secret: string, ahead = 0): string {
  const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567';
  let bits = '';
  for (const letter of secret.replace(/\s/g, '')) {
    bits += alphabet.indexOf(letter).toString(2).padStart(5, '0');
  }
  const key = Buffer.from(
    (bits.match(/.{8}/g) ?? []).map((byte) => parseInt(byte, 2)),
  );
  const counter = Buffer.alloc(8);
  counter.writeBigUInt64BE(BigInt(Math.floor(Date.now() / 30_000) + ahead));
  const hash = createHmac('sha1', key).update(counter).digest();
  const offset = hash[hash.length - 1] & 15;
  const value = hash.readUInt32BE(offset) & 0x7fffffff;
  return String(value % 1_000_000).padStart(6, '0');
}

for (const theme of themes) {
  test(`two-factor login and single sign-on look right with the ${theme} theme`, async ({ browser }, info) => {
    const dir = `screenshots/${info.project.name}/${theme}`;
    const user = `ann-${theme}-${info.project.name}`;

    const admin = await browser.newPage();
    await logIn(admin);
    await chooseTheme(admin, theme);
    const created = await admin.request.post('/admin/people', {
      data: { name: user, password: 'a long enough password' },
    });
    expect(created.status()).toBeLessThan(400);
    // A provider that cannot be reached is enough to see the pages.
    const provider = await admin.request.post('/admin/people/sso', {
      data: {
        id: 'work',
        label: 'Work account',
        issuer: 'https://id.example.com',
        clientId: 'rustpal',
        clientSecret: 'secret',
        enabled: true,
      },
    });
    expect(provider.status()).toBeLessThan(400);
    const problems = watch(admin);
    await visit(admin, problems, '/admin/people/sso', theme, `${dir}/sso-admin.png`);
    await visit(admin, problems, '/admin/people', theme, `${dir}/sso-people.png`);
    await visit(admin, problems, '/admin/people/settings', theme, `${dir}/sso-settings.png`);

    const page = await browser.newPage();
    const own = watch(page);
    await visit(page, own, '/user/login', theme, `${dir}/sso-login.png`);
    await page.getByLabel('Name or email address').fill(user);
    await page.getByLabel('Password').fill('a long enough password');
    await page.getByRole('button', { name: 'Log in' }).click();
    await expect(page).not.toHaveURL(/\/user\/login/);

    await visit(page, own, '/user/account', theme, `${dir}/two-factor-account.png`);
    await visit(page, own, '/user/account/two-factor', theme, `${dir}/two-factor-start.png`);
    await page.getByRole('button', { name: 'Set up' }).click();
    const secret = (await page.locator('code').first().textContent()) ?? '';
    await page.waitForLoadState('networkidle');
    await page.screenshot({ path: `${dir}/two-factor-pending.png`, fullPage: true });
    await page.getByLabel('Code from your app').fill(totp(secret, -1));
    await page.getByRole('button', { name: 'Turn on two-factor login' }).click();
    await expect(page.getByText('Your recovery codes')).toBeVisible();
    await page.screenshot({ path: `${dir}/two-factor-recovery.png`, fullPage: true });
    await visit(page, own, '/user/account/two-factor', theme, `${dir}/two-factor-on.png`);

    await page.request.post('/user/logout');
    const second = await browser.newPage();
    const secondProblems = watch(second);
    await second.goto('/user/login');
    await second.getByLabel('Name or email address').fill(user);
    await second.getByLabel('Password').fill('a long enough password');
    await second.getByRole('button', { name: 'Log in' }).click();
    await expect(second.getByRole('heading', { name: 'Enter your code' })).toBeVisible();
    await second.waitForLoadState('networkidle');
    await second.screenshot({ path: `${dir}/two-factor-code.png`, fullPage: true });
    await second.getByLabel('Code').fill('000000');
    await second.getByRole('button', { name: 'Log in' }).click();
    await expect(second.getByText('The code is incorrect.')).toBeVisible();
    await second.screenshot({ path: `${dir}/two-factor-code-wrong.png`, fullPage: true });
    await second.getByLabel('Code').fill(totp(secret, 1));
    await second.getByRole('button', { name: 'Log in' }).click();
    await expect(second).not.toHaveURL(/\/user\/login/);
    // The wrong code on purpose is answered with a 422.
    expect(secondProblems.filter((problem) => !problem.includes('422'))).toEqual([]);
    expect(own).toEqual([]);
    await page.close();
    await second.close();
    await admin.close();
  });
}
