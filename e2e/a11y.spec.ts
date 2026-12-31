import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { WCAG_22_AA } from './support';

// What people who use a keyboard or a screen reader rely on, beyond what axe
// can see on a page that stands still (WCAG 2.2 AA).

const password = process.env.ADMIN_PASSWORD ?? '';

test('axe runs in this browser and finds problems when there are some', async ({ page }) => {
  // So that a run with no problems means the pages have none, not that axe did not run.
  await page.setContent('<html lang="en"><body><main><img src="data:,"><input></main></body></html>');
  const { violations } = await new AxeBuilder({ page }).withTags(WCAG_22_AA).analyze();
  expect(violations.map(({ id }) => id)).toEqual(expect.arrayContaining(['image-alt', 'label']));
});
const isPhone = (name: string) => name.startsWith('phone');

async function logIn(page: Page) {
  await page.goto('/user/login');
  await page.getByLabel('Name or email address').fill('admin');
  await page.getByLabel('Password').fill(password);
  await page.getByRole('button', { name: 'Log in' }).click();
  await expect(page).not.toHaveURL(/\/user\/login/);
}

const focused = (page: Page) =>
  page.evaluate(() => {
    const element = document.activeElement as HTMLElement | null;
    return {
      tag: element?.tagName.toLowerCase() ?? '',
      text: element?.textContent?.trim() ?? '',
      id: element?.id ?? '',
      invalid: element?.getAttribute('aria-invalid') ?? '',
      inMain: !!element?.closest('#main'),
    };
  });

test('the first Tab reaches a link that skips to the content (2.4.1)', async ({ page }) => {
  for (const path of ['/', '/user/login']) {
    await page.goto(path);
    await page.keyboard.press('Tab');
    const skip = page.getByRole('link', { name: 'Skip to content' });
    await expect(skip, path).toBeFocused();
    await expect(skip, path).toBeInViewport();
    await page.keyboard.press('Enter');
    await expect(page).toHaveURL(/#main$/);
    expect((await focused(page)).id, path).toBe('main');
  }
});

test('administration has one sidebar of links, and marks where you are', async ({ page }, info) => {
  test.skip(isPhone(info.project.name), 'the sidebar is a menu on phones; see the next test');
  expect(password, 'set ADMIN_PASSWORD').not.toBe('');
  await logIn(page);
  await page.goto('/admin/people');
  const nav = page.getByRole('navigation', { name: 'Administration' });
  await expect(nav).toBeVisible();
  await expect(nav.getByRole('heading', { name: 'People' })).toBeVisible();
  await expect(nav.getByRole('link', { name: 'People' })).toHaveAttribute('aria-current', 'page');
  // Every link can be reached with Tab.
  for (const link of await nav.getByRole('link').all()) {
    expect(await link.evaluate((element) => (element as HTMLElement).tabIndex)).toBeGreaterThanOrEqual(0);
  }
});

test('on a phone the administration menu opens, traps focus and closes with Escape', async ({ page }, info) => {
  test.skip(!isPhone(info.project.name), 'phones only');
  await logIn(page);
  await page.goto('/admin/content');
  const trigger = page.getByRole('button', { name: 'Menu' });
  await expect(trigger).toHaveAttribute('aria-expanded', 'false');
  await trigger.focus();
  await page.keyboard.press('Enter');
  const menu = page.getByRole('dialog', { name: 'Administration menu' });
  await expect(menu).toBeVisible();
  await expect(menu.getByRole('link', { name: 'People' })).toBeVisible();
  // Tabbing stays inside the open menu.
  for (let i = 0; i < 25; i++) await page.keyboard.press('Tab');
  expect(await menu.evaluate((element) => element.contains(document.activeElement))).toBe(true);
  await page.keyboard.press('Escape');
  await expect(menu).toBeHidden();
  await expect(trigger).toBeFocused();
});

test('on a phone the site menu opens, traps focus and closes with Escape', async ({ page }, info) => {
  test.skip(!isPhone(info.project.name), 'phones only');
  // A visitor, so the page comes from server-side rendering first.
  await page.goto('/');
  const trigger = page.getByRole('banner').getByRole('button', { name: 'Menu' });
  await expect(trigger).toHaveAttribute('aria-expanded', 'false');
  const box = await trigger.boundingBox();
  expect(box!.width).toBeGreaterThanOrEqual(24);
  expect(box!.height).toBeGreaterThanOrEqual(24);
  await trigger.focus();
  await page.keyboard.press('Enter');
  const menu = page.getByRole('dialog', { name: 'Site menu' });
  await expect(menu).toBeVisible();
  await expect(menu.getByRole('link', { name: 'Home' })).toBeVisible();
  for (let i = 0; i < 10; i++) await page.keyboard.press('Tab');
  expect(await menu.evaluate((element) => element.contains(document.activeElement))).toBe(true);
  await page.keyboard.press('Escape');
  await expect(menu).toBeHidden();
  await expect(trigger).toBeFocused();
});

test('moving to another page announces it and puts focus on its heading (2.4.3, 4.1.3)', async ({
  page,
}, info) => {
  test.skip(isPhone(info.project.name), 'the same on phones, behind the menu');
  await logIn(page);
  await page.goto('/admin/content');
  await page.getByRole('navigation', { name: 'Administration' }).getByRole('link', { name: 'People' }).click();
  await expect(page).toHaveURL(/\/admin\/people$/);
  await expect(page.locator('main h1')).toBeFocused();
  const announcer = page.locator('[aria-live="polite"]').first();
  await expect(announcer).toHaveText(await page.title());
});

test('a form that comes back with errors puts focus on the first field to fix (3.3.1)', async ({ page }) => {
  await page.goto('/user/login');
  await page.getByLabel('Name or email address').fill('admin');
  await page.getByLabel('Password').fill('not the password');
  await page.getByRole('button', { name: 'Log in' }).click();
  const name = page.getByLabel('Name or email address');
  await expect(name).toHaveAttribute('aria-invalid', 'true');
  await expect(name).toBeFocused();
  // The message is read with the field.
  const described = await name.getAttribute('aria-describedby');
  expect(described).toBeTruthy();
  await expect(page.locator(`[id="${described!.split(' ').at(-1)}"]`)).not.toBeEmpty();
});

test('the colour mode can be chosen, and the server keeps it for the next page', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: /^Colour mode/ }).click();
  await page.getByRole('menuitemradio', { name: 'Dark' }).click();
  await expect(page.locator('html')).toHaveAttribute('data-mode', 'dark');
  // A fresh load: the server writes the choice into the HTML.
  const html = await (await page.request.get('/')).text();
  expect(html).toContain('data-mode="dark"');
  await page.reload();
  await expect(page.locator('html')).toHaveAttribute('data-mode', 'dark');
  const background = await page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  expect(background).not.toBe('rgb(255, 255, 255)');

  await page.getByRole('button', { name: /^Colour mode/ }).click();
  await page.getByRole('menuitemradio', { name: 'System' }).click();
  await expect(page.locator('html')).not.toHaveAttribute('data-mode', /./);
  expect(await (await page.request.get('/')).text()).not.toContain('data-mode');
});

test('wider text spacing hides nothing and scrolls nothing sideways (1.4.12)', async ({ page }) => {
  const spacing = `* { line-height: 1.5 !important; letter-spacing: 0.12em !important;
    word-spacing: 0.16em !important; } p { margin-bottom: 2em !important; }`;
  await logIn(page);
  for (const path of ['/', '/user/login', '/admin/content', '/admin/people', '/node/add/article']) {
    await page.goto(path);
    await page.addStyleTag({ content: spacing });
    const wider = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    expect(wider, `${path} scrolls sideways`).toBeLessThanOrEqual(0);
  }
});
