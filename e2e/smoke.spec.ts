import { createHmac } from 'node:crypto';
import { deflateSync } from 'node:zlib';
import { expect, test, type Page } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';
import { checkAccessibility, WCAG_22_AA } from './support';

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
  '/admin/taxonomy/tags',
  '/admin/views',
  '/admin/views/events',
  '/admin/add-view',
  '/admin/media',
  '/admin/media/styles',
  '/admin/menus',
  '/admin/menus/main',
  '/admin/blocks',
  '/admin/site',
  '/admin/people',
  '/admin/people/settings',
  '/admin/people/sso',
  '/admin/permissions',
  '/admin/reports/logs',
  '/admin/reports/status',
  '/admin/config/webhooks',
  '/admin/config/add-webhook',
  '/user/account',
  '/user/account/two-factor',
];

/** Collects what goes wrong in the browser while the page is open. */
function watch(page: Page): string[] {
  const problems: string[] = [];
  page.on('pageerror', (error) => problems.push(`script error: ${error.message}`));
  page.on('response', (response) => {
    if (response.status() >= 500) problems.push(`${response.status()} from ${response.url()}`);
  });
  page.on('console', (message) => {
    // The browser itself reports the page's own 403 and 404 this way. That is not a script
    // error, but a missing stylesheet, image or script is.
    const ownDocument =
      /Failed to load resource/.test(message.text()) && message.location().url === page.url();
    if (message.type() === 'error' && !ownDocument) {
      problems.push(`console: ${message.text()}`);
    }
    if (/hydrat/i.test(message.text())) problems.push(`hydration: ${message.text()}`);
  });
  return problems;
}

/** What the browser keeps of the open page in its history, as text. */
function historyText(page: Page): Promise<string> {
  return page.evaluate(() => JSON.stringify(window.history.state ?? null));
}

/** Whether the history entry of the open page holds a copy of the page. */
function historyHoldsPage(page: Page): Promise<boolean> {
  return page.evaluate(() => window.history.state?.page !== undefined);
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

async function visit(
  page: Page,
  problems: string[],
  path: string,
  theme: string,
  shot: string,
  status?: number,
) {
  const response = await page.goto(path);
  if (status) expect(response?.status(), path).toBe(status);
  else expect(response?.status(), path).toBeLessThan(400);
  await page.waitForLoadState('networkidle');
  await expect(page.locator('html'), path).toHaveAttribute('data-theme', theme);
  await page.screenshot({ path: shot, fullPage: true });
  expect(problems, path).toEqual([]);
  // Nothing may make the page scroll sideways, and plain lists have no indent.
  const layout = await page.evaluate(() => ({
    wider: document.documentElement.scrollWidth - window.innerWidth,
    indented: [...document.querySelectorAll('ul.plain')].filter(
      (list) => getComputedStyle(list).paddingLeft !== '0px',
    ).length,
  }));
  expect(layout.wider, `${path} scrolls sideways`).toBeLessThanOrEqual(0);
  expect(layout.indented, `${path} has an indented plain list`).toBe(0);
  await checkAccessibility(page, `${theme} ${path}`, test.info());
}

/**
 * Posts setup data, and fails at once if the site refuses it. The runs share one site, so what an
 * earlier run made is already there, which the site says as "already".
 */
async function send(page: Page, path: string, options: { headers: Record<string, string>; data: object }) {
  const response = await page.request.post(path, options);
  const text = await response.text();
  const there = response.status() === 422 && /already/.test(text);
  expect(response.ok() || there, `${path}: ${response.status()} ${text.slice(0, 300)}`).toBe(true);
}

/** Adds a content type with a date and a date and time, and content that has them. */
async function addEvent(page: Page): Promise<string> {
  const origin = new URL(page.url()).origin;
  const headers = { Origin: origin };
  const field = (name: string, label: string, field_type: string) => ({
    name,
    label,
    field_type,
    required: false,
    multiple: false,
    vocabulary: null,
  });
  await send(page, '/admin/types', {
    headers,
    data: {
      id: 'event',
      label: 'Event',
      fields: [field('day', 'Day', 'date'), field('starts', 'Starts', 'date_time')],
    },
  });
  await send(page, '/admin/views', {
    headers,
    data: {
      changed: {
        id: 'events',
        label: 'Events',
        path: '/events',
        permission: null,
        content_type: 'event',
        filters: [],
        sort: { by: 'created', descending: true },
        page_size: 10,
        display: {
          type: 'table',
          columns: [{ kind: 'title' }, { kind: 'field', name: 'starts' }, { kind: 'created' }],
        },
        group_by: null,
      },
    },
  });
  await send(page, '/node/add/event', {
    headers,
    data: {
      title: 'A party',
      state: 'published',
      alias: '/party',
      fields: {
        day: [{ type: 'date', value: '2026-12-04' }],
        starts: [{ type: 'date_time', value: '2026-12-04T10:30:00Z' }],
      },
    },
  });
  // A title that is one long word must not widen the page.
  await send(page, '/node/add/event', {
    headers,
    data: {
      title: 'Averyveryverylongtitlethathasnospacesinitatallsothatitcannotbebrokenanywhere'.repeat(3),
      state: 'published',
      alias: '/long',
      fields: {},
    },
  });
  return '/party';
}

/**
 * Opens what the structure pages keep closed, such as the fields of a content type and the
 * form for a new one, so that axe sees those too.
 */
async function openStructureForms(page: Page, problems: string[], theme: string, dir: string) {
  const openAll = async () => {
    const closed = page.locator('main [data-slot=collapsible-trigger][aria-expanded=false]');
    while ((await closed.count()) > 0) await closed.first().click();
  };
  await visit(page, problems, '/admin/types', theme, `${dir}/admin-types-list.png`);
  await page.getByRole('button', { name: 'Add content type' }).click();
  await page.getByRole('button', { name: 'Add field' }).click();
  await expect(page.getByLabel('Label', { exact: true })).toBeFocused();
  await page.getByLabel('Label', { exact: true }).fill('Subtitle');
  await page.screenshot({ path: `${dir}/admin-types-add.png`, fullPage: true });
  await checkAccessibility(page, `${theme} /admin/types (adding)`, test.info());

  await visit(page, problems, '/admin/types/article', theme, `${dir}/admin-types-article-list.png`);
  await openAll();
  await page.screenshot({ path: `${dir}/admin-types-article-open.png`, fullPage: true });
  await checkAccessibility(page, `${theme} /admin/types/article (fields open)`, test.info());
  // Moving a field keeps focus on its buttons (at the bottom, on "up") and says where it went.
  const first = page.locator('[data-field-card]').first();
  const label = await first.getByLabel('Label', { exact: true }).inputValue();
  await page.getByRole('button', { name: `Move ${label} down` }).click();
  await expect(page.getByRole('button', { name: `Move ${label} up` })).toBeFocused();
  await expect(page.locator('body > [aria-live=polite]')).toHaveText(`${label} moved to position 2 of 2.`);

  for (const path of ['/admin/workflows', '/admin/taxonomy', '/admin/menus']) {
    await visit(page, problems, path, theme, `${dir}/admin-${name(path)}-list.png`);
    await page.getByRole('main').getByRole('button', { name: /^Add / }).first().click();
    await page.screenshot({ path: `${dir}/admin-${name(path)}-add.png`, fullPage: true });
    await checkAccessibility(page, `${theme} ${path} (adding)`, test.info());
  }

  await visit(page, problems, '/admin/blocks', theme, `${dir}/admin-blocks-list.png`);
  await page.getByRole('button', { name: 'Add block' }).click();
  await openAll();
  await page.screenshot({ path: `${dir}/admin-blocks-open.png`, fullPage: true });
  await checkAccessibility(page, `${theme} /admin/blocks (blocks open)`, test.info());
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

    const admin = await (await browser.newContext()).newPage();
    const adminProblems = watch(admin);
    await logIn(admin);
    await chooseTheme(admin, theme);
    await openRegistration(admin);
    const article = await addArticle(admin, `A page in the ${theme} theme`);
    const event = await addEvent(admin);
    await addStories(admin);
    for (const path of [...adminPages, event, '/events', '/long', '/node/add/event']) {
      await visit(admin, adminProblems, path, theme, `${dir}/admin-${name(path)}.png`);
    }
    await openStructureForms(admin, adminProblems, theme, dir);

    // A visitor who is not logged in, so server-side rendering is used.
    const visitor = await (await browser.newContext()).newPage();
    const visitorProblems = watch(visitor);
    const found = ['/search', '/search?q=theme', '/search?q=nothingmatchesthis'];
    const stories = ['/stories', '/stories?q=theme', '/stories?q=nothingmatchesthis'];
    for (const path of [...publicPages, article, event, '/events', '/long', ...found, ...stories]) {
      await visit(visitor, visitorProblems, path, theme, `${dir}/visitor-${name(path)}.png`);
    }
    await visit(visitor, visitorProblems, '/node/999999', theme, `${dir}/visitor-missing.png`, 404);
    await visit(visitor, visitorProblems, '/admin/content', theme, `${dir}/visitor-denied.png`, 403);
    await admin.close();
    await visitor.close();
  });
}

/** The props of a page, as the server writes them into its HTML. */
async function propsOf(page: Page, path: string): Promise<any> {
  await page.goto(path);
  return page.evaluate(() => JSON.parse(document.querySelector('script[data-page="app"]')?.textContent ?? '{}').props);
}

/** Text with every kind of formatting the editor makes, to see the prose styles. */
const richText = `<p>Fjords are long, narrow inlets with steep sides, carved by glaciers. This page shows
<strong>rich text</strong> with <em>emphasis</em>, <a href="https://example.com/">a link to another site</a>
and <code>inline code</code>.</p>
<h2>Where fjords are found</h2>
<p>Most are in Norway, Chile, New Zealand, Greenland and Canada. A paragraph that is long enough to wrap
over several lines, so that the line length and the spacing between lines can be judged.</p>
<ul><li>A first point</li><li>A second point, long enough to wrap onto another line on a phone</li>
<li>A point with a list in it<ul><li>One inside</li><li>Two inside</li></ul></li></ul>
<h3>How they are made</h3>
<ol><li>A glacier cuts a valley below the sea.</li><li>The ice melts, and the sea fills the valley.</li></ol>
<blockquote><p>The water was so still that the mountains stood in it upside down.</p></blockquote>
<pre><code>fn depth(fjord: &amp;Fjord) -> u32 {
    fjord.soundings.iter().copied().max().unwrap_or(0)
}</code></pre>
<hr>
<h4>A note</h4>
<p>The last paragraph, after a rule.</p>`;

for (const theme of themes) {
  test(`public pages with blocks and rich text look right with the ${theme} theme`, async ({ browser }, info) => {
    expect(password, 'set ADMIN_PASSWORD').not.toBe('');
    const dir = `screenshots/${info.project.name}/${theme}`;
    const admin = await (await browser.newContext()).newPage();
    await logIn(admin);
    await chooseTheme(admin, theme);
    const headers = { 'x-inertia': 'true' };

    // An article with rich text, found by its own word.
    const word = `fjord${info.project.name.replace(/\W/g, '')}${theme}`;
    const made = await admin.request.post('/node/add/article', {
      headers,
      maxRedirects: 0,
      data: {
        title: `How fjords are made (${word})`,
        state: 'published',
        alias: '',
        fields: { body: [{ type: 'html', value: richText }] },
      },
    });
    expect(made.status(), await made.text()).toBeLessThan(400);
    const rich = new URL(made.headers()['location'] ?? '/', 'http://site').pathname;
    expect(rich).toMatch(/^\/node\/\d+$/);

    // A list display of the same articles.
    if ((await admin.request.get('/story-list')).status() === 404) {
      const view = {
        id: 'story_list',
        label: 'Story list',
        path: '/story-list',
        permission: null,
        content_type: 'article',
        filters: [],
        sort: { by: 'created', descending: true },
        page_size: 6,
        display: { type: 'list', columns: [{ kind: 'title' }, { kind: 'created' }, { kind: 'type' }] },
        group_by: null,
      };
      const saved = await admin.request.post('/admin/views', { headers, maxRedirects: 0, data: { original: null, changed: view } });
      expect(saved.status()).toBeLessThan(400);
    }

    // A main menu with links under links, and blocks in every region. Put back as they were at the end.
    const menu = (await propsOf(admin, '/admin/menus/main')).menu;
    const placed = (await propsOf(admin, '/admin/blocks')).placed;
    const url = (label: string, value: string, children: object[] = []) => ({
      label,
      target: { kind: 'url', value },
      children,
    });
    const fuller = {
      ...menu,
      links: [
        url('Home', '/'),
        url('Stories', '/stories', [url('Story list', '/story-list'), url('Events', '/events')]),
        url('Search', '/search'),
        url('About fjords', rich),
      ],
    };
    const everywhere = { paths: [], content_types: [], roles: [] };
    const blocks = [
      ...placed,
      {
        title: 'About this site',
        region: 'sidebar',
        block_type: 'text',
        settings: { text: '<p>A site about fjords, with <a href="/stories">stories</a> and events.</p>' },
        show: everywhere,
      },
      { title: 'Explore', region: 'sidebar', block_type: 'menu', settings: { menu: 'main' }, show: everywhere },
      { title: 'Explore', region: 'footer', block_type: 'menu', settings: { menu: 'main' }, show: everywhere },
      {
        title: 'Contact',
        region: 'footer',
        block_type: 'text',
        settings: { text: '<p>Write to <a href="mailto:hello@example.com">hello@example.com</a>.</p>' },
        show: everywhere,
      },
    ];
    const save = async (path: string, original: object, changed: object) => {
      const reply = await admin.request.post(path, { headers, maxRedirects: 0, data: { original, changed } });
      expect(reply.status(), `${path}: ${(await reply.text()).slice(0, 300)}`).toBeLessThan(400);
    };
    await save('/admin/menus', menu, fuller);
    await save('/admin/blocks', placed, blocks);
    try {
      const problems = watch(admin);
      await visit(admin, problems, rich, theme, `${dir}/blocks-admin-rich.png`);

      const visitor = await (await browser.newContext()).newPage();
      const seen = watch(visitor);
      const paths: [string, string][] = [
        ['/', 'home'],
        [rich, 'rich'],
        ['/stories', 'stories'],
        ['/story-list', 'story-list'],
        ['/events', 'events'],
        [`/search?q=${word}`, 'search'],
      ];
      for (const [path, shot] of paths) {
        await visit(visitor, seen, path, theme, `${dir}/blocks-${shot}.png`);
      }
      await visit(visitor, seen, '/user/verify/not-a-real-token', theme, `${dir}/blocks-notice.png`);
      await visit(visitor, seen, '/no/such/page', theme, `${dir}/blocks-missing.png`, 404);
      // Links under a menu link open from the header on wide screens.
      if (!info.project.name.startsWith('phone')) {
        await visitor.goto('/');
        await visitor.getByRole('button', { name: 'More links under Stories' }).click();
        await expect(visitor.getByRole('menuitem', { name: 'Story list' })).toBeVisible();
        await visitor.screenshot({ path: `${dir}/blocks-submenu.png` });
      }
      await visitor.close();
    } finally {
      // The server stores them in its own form, so compare with what it has now.
      await save('/admin/blocks', (await propsOf(admin, '/admin/blocks')).placed, placed);
      await save('/admin/menus', (await propsOf(admin, '/admin/menus/main')).menu, menu);
      await admin.close();
    }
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

    const admin = await (await browser.newContext()).newPage();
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
        clientId: 'drust',
        clientSecret: 'secret',
        enabled: true,
      },
    });
    expect(provider.status()).toBeLessThan(400);
    const problems = watch(admin);
    await visit(admin, problems, '/admin/people/sso', theme, `${dir}/sso-admin.png`);
    await visit(admin, problems, '/admin/people', theme, `${dir}/sso-people.png`);
    await visit(admin, problems, '/admin/people/settings', theme, `${dir}/sso-settings.png`);

    const page = await (await browser.newContext()).newPage();
    const own = watch(page);
    await visit(page, own, '/user/login', theme, `${dir}/sso-login.png`);
    await page.getByLabel('Name or email address').fill(user);
    await page.getByLabel('Password').fill('a long enough password');
    await page.getByRole('button', { name: 'Log in' }).click();
    await expect(page).not.toHaveURL(/\/user\/login/);

    await visit(page, own, '/user/account', theme, `${dir}/two-factor-account.png`);
    await visit(page, own, '/user/account/two-factor', theme, `${dir}/two-factor-start.png`);
    await page.getByLabel('Your password').fill('a long enough password');
    await page.getByRole('button', { name: 'Set up' }).click();
    await expect(page.getByRole('button', { name: 'Turn on two-factor login' })).toBeVisible();
    const secret = (await page.locator('code').first().textContent()) ?? '';
    await page.waitForLoadState('networkidle');
    await page.screenshot({ path: `${dir}/two-factor-pending.png`, fullPage: true });
    // The QR code is an image with a name; the key and the link are its text alternative.
    const qr = page.getByRole('img', { name: 'QR code for adding this site to your authenticator app' });
    await expect(qr).toBeVisible();
    await expect(qr.locator('path')).toHaveAttribute('d', /^M/);
    expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)).toBeLessThanOrEqual(0);
    await checkAccessibility(page, 'two-factor setup with its QR code', info);
    await page.getByLabel('Code from your app').fill(totp(secret));
    await page.getByRole('button', { name: 'Turn on two-factor login' }).click();
    await expect(page.getByText('Your recovery codes')).toBeVisible();
    await page.screenshot({ path: `${dir}/two-factor-recovery.png`, fullPage: true });
    // The site is plain HTTP, where the history cannot be encrypted: the codes stay out of it.
    expect(await page.evaluate(() => window.isSecureContext)).toBe(false);
    const code = (await page.locator('ul.font-mono li').first().textContent()) ?? '';
    expect(code).not.toBe('');
    await expect.poll(() => historyHoldsPage(page)).toBe(false);
    expect(await historyText(page)).not.toContain(code);
    // Going back to them, after leaving, shows the two-factor page without them.
    await page.getByRole('navigation', { name: 'Breadcrumb' }).getByRole('link', { name: 'Your account' }).click();
    await expect(page).toHaveURL(/\/user\/account$/);
    await page.goBack();
    await expect(page).toHaveURL(/\/user\/account\/two-factor$/);
    await expect(page.getByRole('heading', { name: 'Two-factor login' })).toBeVisible();
    await expect(page.getByText('Your recovery codes')).toHaveCount(0);
    await expect(page.getByText(code)).toHaveCount(0);
    await visit(page, own, '/user/account/two-factor', theme, `${dir}/two-factor-on.png`);

    await page.request.post('/user/logout');
    const second = await (await browser.newContext()).newPage();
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
    const admin = await (await browser.newContext()).newPage();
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
    await expect(admin.getByText('2 items chosen')).toBeVisible();
    await admin.screenshot({ path: `${dir}/content-bulk-bar.png`, fullPage: true });
    await admin.getByRole('button', { name: 'Delete', exact: true }).click();
    const confirm = admin.getByRole('alertdialog');
    await expect(confirm).toBeVisible();
    await admin.screenshot({ path: `${dir}/content-bulk-confirm.png`, fullPage: true });
    await confirm.getByRole('button', { name: 'Delete 2 items' }).click();
    await expect(admin.getByText('2 items were deleted.')).toBeVisible();
    await admin.screenshot({ path: `${dir}/content-bulk-report.png`, fullPage: true });
    await checkAccessibility(admin, `${theme} bulk report`, info);

    // The row's menu of actions.
    await admin.getByRole('button', { name: /^Actions for / }).first().click();
    await expect(admin.getByRole('menuitem', { name: 'Edit' })).toBeVisible();
    await admin.screenshot({ path: `${dir}/content-row-menu.png`, fullPage: true });
    await admin.keyboard.press('Escape');

    // A content type and a vocabulary that nothing uses can be deleted; ones in use say why.
    await change(admin, '/admin/types', { id: tag, label: 'Spare', workflow: null, fields: [] });
    await change(admin, '/admin/taxonomy', { id: tag, label: 'Spare' });
    await change(admin, `/admin/taxonomy/${tag}`, { name: 'One' });

    // Dialogs fade in and out; axe measures contrast only once they are still.
    const settled = (role: 'dialog' | 'alertdialog') =>
      admin.getByRole(role).evaluate((element) =>
        Promise.all(element.getAnimations({ subtree: true }).map((animation) => animation.finished)),
      );
    const closed = () => expect(admin.locator('[role=dialog], [role=alertdialog]')).toHaveCount(0);

    // Deleting asks first, in a dialog.
    const confirmDelete = async (trigger: string) => {
      await admin.getByRole('button', { name: trigger }).click();
      const dialog = admin.getByRole('alertdialog');
      await expect(dialog).toBeVisible();
      await dialog.getByRole('button', { name: 'Delete', exact: true }).click();
    };

    await admin.goto('/admin/types/article');
    await admin.getByRole('button', { name: 'Delete content type' }).scrollIntoViewIfNeeded();
    await admin.getByRole('button', { name: 'Delete content type' }).click();
    await settled('alertdialog');
    await admin.screenshot({ path: `${dir}/type-delete-dialog.png` });
    await checkAccessibility(admin, `${theme} /admin/types/article (delete dialog)`, test.info());
    await admin.getByRole('alertdialog').getByRole('button', { name: 'Delete', exact: true }).click();
    await expect(admin.getByRole('alert').filter({ hasText: 'in use' }).first()).toBeVisible();
    await closed();
    await admin.screenshot({ path: `${dir}/type-delete-refused.png`, fullPage: true });
    await checkAccessibility(admin, `${theme} /admin/types/article (delete refused)`, test.info());
    // The refusal is a 422, which the browser logs; it is expected here.
    problems.length = 0;

    await visit(admin, problems, `/admin/taxonomy/${tag}`, theme, `${dir}/terms.png`);
    await admin.getByRole('button', { name: 'Rename One' }).click();
    await expect(admin.getByLabel('New name')).toBeFocused();
    await settled('dialog');
    await checkAccessibility(admin, `${theme} /admin/taxonomy/${tag} (rename dialog)`, test.info());
    await admin.keyboard.press('Escape');
    await closed();
    await confirmDelete('Delete vocabulary');
    await expect(admin.getByRole('alert').filter({ hasText: '1 term' }).first()).toBeVisible();
    await closed();
    await admin.screenshot({ path: `${dir}/vocabulary-delete-refused.png`, fullPage: true });
    await checkAccessibility(admin, `${theme} /admin/taxonomy/${tag} (delete refused)`, test.info());
    problems.length = 0;

    await visit(admin, problems, `/admin/types/${tag}`, theme, `${dir}/type-delete-button.png`);
    await confirmDelete('Delete content type');
    await expect(admin).toHaveURL(/\/admin\/types$/);
    await admin.screenshot({ path: `${dir}/types-after-delete.png`, fullPage: true });
    await admin.close();
  });

  test(`editing content, its versions and its schedule work with the ${theme} theme`, async ({ browser }, info) => {
    expect(password, 'set ADMIN_PASSWORD').not.toBe('');
    const dir = `screenshots/${info.project.name}/${theme}`;
    const tag = `zz${info.project.name.replace(/\W/g, '')}${theme}`;
    const admin = await (await browser.newContext()).newPage();
    const problems = watch(admin);
    await logIn(admin);
    await chooseTheme(admin, theme);
    problems.length = 0;

    // Versions: save twice more, then the history, a comparison and one version.
    const story = await addArticle(admin, `A story with history ${tag}`);
    for (const [title, note] of [
      [`A story with a history ${tag}`, 'Better title'],
      [`A story with a long history ${tag}`, 'Longer title'],
    ]) {
      await admin.goto(`${story}/edit`);
      await admin.getByLabel('Title').fill(title);
      await admin.getByLabel('Note for the team (optional)').fill(note);
      await admin.getByRole('button', { name: 'Save' }).click();
      await expect(admin).not.toHaveURL(/\/edit$/);
    }
    await visit(admin, problems, `${story}/edit`, theme, `${dir}/content-edit.png`);
    // The formatting toolbar: one stop for Tab, arrow keys between its buttons.
    const toolbar = admin.getByRole('toolbar', { name: 'Body formatting' });
    await toolbar.getByRole('button', { name: 'Bold' }).focus();
    await admin.keyboard.press('ArrowRight');
    await expect(toolbar.getByRole('button', { name: 'Italic' })).toBeFocused();
    await expect(toolbar.getByRole('button', { name: 'Bold' })).toHaveAttribute('tabindex', '-1');
    await admin.getByRole('textbox', { name: 'Body', exact: true }).click();
    await admin.keyboard.press('ControlOrMeta+b');
    await expect(toolbar.getByRole('button', { name: 'Bold' })).toHaveAttribute('aria-pressed', 'true');
    // A link, from the keyboard: type, choose the words, go back to the toolbar.
    await admin.keyboard.type('Read the guide');
    await admin.keyboard.press('Shift+Home');
    await admin.keyboard.press('Shift+Tab');
    await expect(toolbar.getByRole('button', { name: 'Italic' })).toBeFocused();
    await admin.keyboard.press('ArrowRight');
    await expect(toolbar.getByRole('button', { name: 'Link' })).toBeFocused();
    await admin.keyboard.press('Enter');
    const linkDialog = admin.getByRole('dialog', { name: 'Add a link' });
    await expect(linkDialog).toBeVisible();
    await expect(linkDialog.getByLabel('Link address')).toBeFocused();
    await expect(admin.getByRole('tooltip')).toHaveCount(0);
    // The dialog fades in; wait for it, so the picture and axe see it as it ends up.
    await admin.evaluate(() => Promise.all(document.getAnimations().filter((animation) => animation.effect?.getTiming().iterations !== Infinity).map((animation) => animation.finished)));
    await admin.screenshot({ path: `${dir}/content-link-dialog.png`, fullPage: true });
    await checkAccessibility(admin, `${theme} link dialog`, info);
    await admin.keyboard.type('https://example.com/guide');
    await admin.keyboard.press('Enter');
    await expect(linkDialog).toBeHidden();
    await expect(toolbar.getByRole('button', { name: 'Link' })).toBeFocused();
    const body = admin.getByRole('textbox', { name: 'Body', exact: true });
    await expect(body.locator('a[href="https://example.com/guide"]')).toHaveText('Read the guide');
    await expect(toolbar.getByRole('button', { name: 'Link' })).toHaveAttribute('aria-pressed', 'true');
    // The words are still chosen, so it opens again to change the link; Escape changes nothing.
    await admin.keyboard.press('Enter');
    const changeDialog = admin.getByRole('dialog', { name: 'Change the link' });
    await expect(changeDialog.getByLabel('Link address')).toHaveValue('https://example.com/guide');
    await expect(changeDialog.getByRole('button', { name: 'Remove link' })).toBeVisible();
    await admin.evaluate(() => Promise.all(document.getAnimations().filter((animation) => animation.effect?.getTiming().iterations !== Infinity).map((animation) => animation.finished)));
    await admin.screenshot({ path: `${dir}/content-link-change.png`, fullPage: true });
    await admin.keyboard.press('Escape');
    await expect(admin.getByRole('dialog')).toBeHidden();
    await expect(toolbar.getByRole('button', { name: 'Link' })).toBeFocused();
    await expect(body.locator('a')).toHaveCount(1);

    await visit(admin, problems, `${story}/history`, theme, `${dir}/content-history.png`);
    await admin.getByRole('button', { name: 'Compare versions' }).click();
    await expect(admin).toHaveURL(/\/compare\?/);
    await visit(admin, problems, new URL(admin.url()).pathname + new URL(admin.url()).search, theme, `${dir}/content-compare.png`);
    await expect(admin.getByText('Added:', { exact: false }).first()).toBeAttached();
    await admin.goto(`${story}/history`);
    const version = await admin.getByRole('link', { name: /^Version saved/ }).last().getAttribute('href');
    await visit(admin, problems, version ?? '', theme, `${dir}/content-revision.png`);

    // Scheduling a change and sharing a preview.
    await visit(admin, problems, `${story}/schedule`, theme, `${dir}/content-schedule.png`);
    const tomorrow = new Date(Date.now() + 86_400_000);
    const pad = (n: number) => String(n).padStart(2, '0');
    await admin.getByLabel(/^Date/).fill(`${tomorrow.getFullYear()}-${pad(tomorrow.getMonth() + 1)}-${pad(tomorrow.getDate())}`);
    await admin.getByLabel(/^Time/).fill('09:30');
    await admin.getByRole('button', { name: 'Schedule', exact: true }).click();
    await expect(admin.getByText('Waiting', { exact: true })).toBeVisible();
    await admin.getByRole('button', { name: 'Make a link' }).click();
    await expect(admin.getByText('Copy this link now.')).toBeVisible();
    await admin.waitForLoadState('networkidle');
    await admin.screenshot({ path: `${dir}/content-schedule-done.png`, fullPage: true });
    await checkAccessibility(admin, `${theme} schedule with a link`, info);

    // Moderated content: the form's buttons, and the box editors see on its pages.
    await change(admin, '/admin/types', { id: `${tag}m`, label: 'Reviewed', workflow: 'editorial', fields: [] });
    await admin.goto(`/node/add/${tag}m`);
    await admin.getByLabel('Title').fill(`Reviewed story ${tag}`);
    await admin.screenshot({ path: `${dir}/content-moderated-form.png`, fullPage: true });
    await admin.getByRole('button', { name: 'Publish', exact: true }).click();
    await expect(admin).not.toHaveURL(/\/node\/add/);
    const reviewed = new URL(admin.url()).pathname;
    await visit(admin, problems, `${reviewed}/edit`, theme, `${dir}/content-moderated-edit.png`);
    await admin.getByRole('button', { name: 'Save as draft' }).click();
    await expect(admin).toHaveURL(/\/draft$/);
    await visit(admin, problems, new URL(admin.url()).pathname, theme, `${dir}/content-moderation-draft.png`);
    await expect(admin.getByRole('complementary', { name: 'Moderation' })).toBeVisible();
    await visit(admin, problems, reviewed, theme, `${dir}/content-moderation-live.png`);

    await admin.close();
  });
}

/** A PNG of a colour gradient, `width` by `height` pixels, made here so the test needs no files. */
function gradientPng(width: number, height: number): Buffer {
  const table = Array.from({ length: 256 }, (_, n) => {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
  });
  const crc = (bytes: Buffer) => {
    let c = 0xffffffff;
    for (const byte of bytes) c = table[(c ^ byte) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const chunk = (type: string, data: Buffer) => {
    const length = Buffer.alloc(4);
    length.writeUInt32BE(data.length);
    const body = Buffer.concat([Buffer.from(type, 'ascii'), data]);
    const sum = Buffer.alloc(4);
    sum.writeUInt32BE(crc(body));
    return Buffer.concat([length, body, sum]);
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  header.set([8, 2, 0, 0, 0], 8);
  const rows = Buffer.alloc((width * 3 + 1) * height);
  for (let y = 0; y < height; y++) {
    const row = y * (width * 3 + 1);
    for (let x = 0; x < width; x++) {
      rows.set([Math.round((x / width) * 255), Math.round((y / height) * 200), 160], row + 1 + x * 3);
    }
  }
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', header),
    chunk('IDAT', deflateSync(rows)),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

for (const theme of themes) {
  test(`the media library works with the ${theme} theme`, async ({ browser }, info) => {
    expect(password, 'set ADMIN_PASSWORD').not.toBe('');
    const dir = `screenshots/${info.project.name}/${theme}`;
    const tag = `zz${info.project.name.replace(/\W/g, '')}${theme}`;
    const admin = await (await browser.newContext()).newPage();
    const problems = watch(admin);
    await logIn(admin);
    await chooseTheme(admin, theme);
    problems.length = 0;

    // Uploading with the file field, then the item's own page.
    await visit(admin, problems, '/admin/media', theme, `${dir}/media-library.png`);
    await admin.getByLabel('Upload a file').setInputFiles({
      name: `gradient-${tag}.png`,
      mimeType: 'image/png',
      buffer: gradientPng(640, 400),
    });
    await admin.getByLabel('Describe the image for people who cannot see it').fill('A gradient from blue to pink');
    await admin.getByRole('button', { name: 'Upload', exact: true }).click();
    await expect(admin).toHaveURL(/\/admin\/media\/\d+$/);
    const item = new URL(admin.url()).pathname;
    await visit(admin, problems, item, theme, `${dir}/media-item.png`);

    // The focal point moves with the arrow keys as well as by clicking.
    await admin.getByRole('button', { name: 'Focal point picker' }).focus();
    await admin.keyboard.press('Shift+ArrowRight');
    await admin.keyboard.press('ArrowUp');
    await expect(admin.getByLabel('Left, in percent')).toHaveValue('60');
    await expect(admin.getByLabel('Top, in percent')).toHaveValue('49');
    await expect(admin.getByText('The focal point is 60% from the left and 49% from the top.')).toBeVisible();
    const saved = admin.waitForResponse((response) => response.url().endsWith('/focal-point'));
    await admin.getByRole('button', { name: 'Save focal point' }).click();
    expect((await saved).status()).toBeLessThan(400);
    await admin.goto(item);
    await expect(admin.getByLabel('Left, in percent')).toHaveValue('60');

    // The library with something in it, and its search.
    await visit(admin, problems, '/admin/media', theme, `${dir}/media-library-items.png`);
    await admin.getByLabel('Search the library').fill(`gradient-${tag}`);
    await expect(admin.getByRole('button', { name: new RegExp(`gradient-${tag}`) }).first()).toBeVisible();
    await expect(admin.getByRole('button', { name: /gradient-/ }).filter({ hasNotText: tag })).toHaveCount(0);
    await admin.getByLabel('Search the library').fill('nothingmatchesthis');
    await expect(admin.getByText('Nothing matches')).toBeVisible();
    await admin.screenshot({ path: `${dir}/media-library-nothing.png`, fullPage: true });

    // The dialog that the editor opens: focus goes in, Escape closes it, focus comes back.
    await admin.goto('/node/add/article');
    const image = admin.getByRole('toolbar', { name: 'Body formatting' }).getByRole('button', { name: 'Image' });
    // From the keyboard, as the toolbar keeps the editor focused when it is clicked.
    await image.focus();
    await admin.keyboard.press('Enter');
    const dialog = admin.getByRole('dialog', { name: 'Media library' });
    await expect(dialog).toBeVisible();
    await expect(dialog.getByLabel('Search the library')).toBeFocused();
    await expect(dialog.getByRole('button', { name: new RegExp(`gradient-${tag}`) }).first()).toBeVisible();
    await admin.screenshot({ path: `${dir}/media-dialog.png` });
    await checkAccessibility(admin, `${theme} media dialog`, info);
    await admin.keyboard.press('Escape');
    await expect(dialog).toBeHidden();
    await expect(image).toBeFocused();
    await image.click();
    await dialog.getByLabel('Search the library').fill(`gradient-${tag}`);
    await dialog.getByRole('button', { name: new RegExp(`gradient-${tag}`) }).first().click();
    await expect(dialog).toBeHidden();
    await expect(admin.getByRole('textbox', { name: 'Body', exact: true }).locator('img')).toHaveCount(1);

    // Image styles: adding one, and deleting it after a question.
    await admin.goto('/admin/media/styles');
    await admin.getByLabel(/^Name/).last().fill(`Banner ${tag}`);
    await admin.getByLabel(/^ID/).fill(tag);
    await admin.getByLabel(/^Width in pixels/).last().fill('1200');
    await admin.getByLabel(/^Height in pixels/).last().fill('400');
    await admin.getByRole('button', { name: 'Add style' }).click();
    const card = admin.getByRole('listitem').filter({ has: admin.getByRole('heading', { name: `Banner ${tag}` }) });
    await expect(card).toBeVisible();
    await expect(card.getByText('fits inside 1200 × 400 px')).toBeVisible();
    await card.getByRole('button', { name: `Delete Banner ${tag}` }).click();
    const confirm = admin.getByRole('alertdialog');
    await expect(confirm).toBeVisible();
    await admin.screenshot({ path: `${dir}/styles-delete-confirm.png` });
    await confirm.getByRole('button', { name: 'Delete style' }).click();
    await expect(admin.getByRole('heading', { name: `Banner ${tag}` })).toHaveCount(0);
    expect(problems).toEqual([]);
    await admin.close();
  });
}

test('a list that allows several values shows checkboxes and keeps the ones ticked', async ({
  browser,
}) => {
  const page = await (await browser.newContext()).newPage();
  await logIn(page);
  // The type is made through the same address as the type form uses.
  const kind = `survey${Date.now()}`;
  const made = await page.evaluate(async (id) => {
    const reply = await fetch('/admin/types', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        id,
        label: 'Survey',
        fields: [
          {
            name: 'colours',
            label: 'Colours',
            field_type: 'list',
            multiple: true,
            options: [
              { key: 'red', label: 'Red' },
              { key: 'green', label: 'Green' },
              { key: 'blue', label: 'Blue' },
            ],
          },
        ],
      }),
    });
    return reply.status;
  }, kind);
  expect(made).toBeLessThan(400);

  await page.goto(`/node/add/${kind}`);
  const group = page.getByRole('group', { name: 'Colours' });
  await expect(group.getByRole('checkbox')).toHaveCount(3);
  await expect(group.getByRole('combobox')).toHaveCount(0);
  // Ticked out of order: they are stored in the order of the choices.
  await group.getByLabel('Blue').check();
  await group.getByLabel('Red').check();
  await page.getByLabel('Title').fill('Two colours');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page).not.toHaveURL(/\/node\/add/);

  await page.goto(`${new URL(page.url()).pathname}/edit`);
  const again = page.getByRole('group', { name: 'Colours' });
  await expect(again.getByLabel('Red')).toBeChecked();
  await expect(again.getByLabel('Green')).not.toBeChecked();
  await expect(again.getByLabel('Blue')).toBeChecked();
  await page.close();
});

test('a page whose component has no file says that it cannot be shown', async ({ browser }) => {
  const page = await (await browser.newContext()).newPage();
  const problems: string[] = [];
  page.on('console', (message) => problems.push(message.text()));
  // The server never names a missing component, so the answer to a move
  // within the site is changed on its way.
  await page.route('**/user/login', async (route) => {
    if (!route.request().headers()['x-inertia']) return route.continue();
    const reply = await route.fetch();
    const data = await reply.json();
    await route.fulfill({ response: reply, json: { ...data, component: 'NoSuchPage' } });
  });
  await page.goto('/');
  await page.getByRole('link', { name: 'Log in' }).click();
  await expect(page.getByRole('heading', { name: 'This page could not be shown.' })).toBeVisible();
  // A live site does not tell visitors what is missing; the console does.
  await expect(page.getByText('NoSuchPage')).toHaveCount(0);
  expect(problems.join('\n')).toContain('There is no page component called NoSuchPage');
  await page.close();
});

for (const theme of themes) {
  test(`people, redirects and webhooks look right with the ${theme} theme`, async ({ browser }, info) => {
    expect(password, 'set ADMIN_PASSWORD').not.toBe('');
    const dir = `screenshots/${info.project.name}/${theme}`;
    const tag = `${theme}-${info.project.name}`;
    const context = await browser.newContext();
    const admin = await context.newPage();
    await logIn(admin);
    await chooseTheme(admin, theme);
    const problems = watch(admin);

    // One person's page, and asking before deleting them.
    const person = `bob-${tag}`;
    await change(admin, '/admin/people', { name: person, email: '', password: 'a long enough password' });
    await admin.goto(`/admin/people?q=${person}`);
    const href = await admin.getByRole('link', { name: person, exact: true }).first().getAttribute('href');
    const path = new URL(href ?? '', admin.url()).pathname;
    expect(path).toMatch(/^\/admin\/people\/\d+$/);
    await visit(admin, problems, path, theme, `${dir}/admin-person.png`);
    await admin.getByRole('button', { name: 'Delete account' }).click();
    const dialog = admin.getByRole('alertdialog');
    await expect(dialog).toBeVisible();
    // It fades in; what it looks like and its contrast count once it is there.
    await dialog.evaluate((element) =>
      Promise.all(element.getAnimations({ subtree: true }).map((animation) => animation.finished)),
    );
    await admin.screenshot({ path: `${dir}/admin-person-delete.png` });
    // Only the dialog: what is behind it cannot be used while it is open.
    const inDialog = await new AxeBuilder({ page: admin }).include('[role=alertdialog]').withTags(WCAG_22_AA).analyze();
    expect(inDialog.violations.map(({ id, help }) => `${id}: ${help}`), 'the delete dialog').toEqual([]);
    await dialog.getByRole('button', { name: 'Delete account' }).click();
    await expect(admin).toHaveURL(/\/admin\/people$/);

    // Redirects, with one in the list.
    await change(admin, '/admin/config/redirects', { source: `/old-${tag}`, target: '/search', status: 301 });
    await visit(admin, problems, '/admin/config/redirects', theme, `${dir}/admin-redirects.png`);

    // A webhook: the secret is shown once, then its own page. It sends nothing,
    // and its address is a public one that needs no name lookup.
    await admin.goto('/admin/config/add-webhook');
    await admin.getByLabel('Name', { exact: true }).fill(`Hook ${tag}`);
    await admin.getByLabel('Address', { exact: true }).fill('https://1.1.1.1/hooks/drust');
    await admin.getByRole('switch', { name: 'Send requests' }).click();
    await admin.getByRole('button', { name: 'Add webhook' }).click();
    const secretHeading = admin.getByRole('heading', { name: `Secret of “Hook ${tag}”` });
    await expect(secretHeading).toBeVisible();
    const secret = await admin.getByLabel('Secret', { exact: true }).inputValue();
    expect(secret).toMatch(/^whsec_/);
    // The site is plain HTTP, where the history cannot be encrypted: the secret stays out of it.
    expect(await admin.evaluate(() => window.isSecureContext)).toBe(false);
    await expect.poll(() => historyHoldsPage(admin)).toBe(false);
    expect(await historyText(admin)).not.toContain(secret);
    await admin.getByRole('button', { name: 'Copy secret' }).click();
    await expect(admin.getByRole('status').filter({ hasText: 'Copied' })).toBeVisible();
    await admin.screenshot({ path: `${dir}/admin-webhook-secret.png`, fullPage: true });
    await checkAccessibility(admin, `${theme} webhook secret`, test.info());
    await admin.getByRole('link', { name: 'Go to the webhook' }).click();
    await expect(admin).toHaveURL(/\/admin\/config\/webhooks\/\d+$/);
    const hookPath = new URL(admin.url()).pathname;
    // Going back to the secret shows the empty form it came from, and the secret is gone.
    await admin.goBack();
    await expect(admin).toHaveURL(/\/admin\/config\/add-webhook$/);
    await expect(admin.getByRole('heading', { name: 'Add a webhook' })).toBeVisible();
    await expect(secretHeading).toHaveCount(0);
    await admin.goForward();
    await expect(admin).toHaveURL(new RegExp(`${hookPath}$`));
    await visit(admin, problems, hookPath, theme, `${dir}/admin-webhook.png`);

    // A new secret: going back to it, or opening it again, shows the webhook's page.
    const hookHeading = admin.getByRole('heading', { name: `Hook ${tag}`, exact: true });
    const newSecret = async () => {
      await admin.getByRole('button', { name: 'Make a new secret' }).click();
      await admin.getByRole('alertdialog').getByRole('button', { name: 'Make a new secret' }).click();
      await expect(secretHeading).toBeVisible();
      await expect(admin).toHaveURL(new RegExp(`${hookPath}/secret$`));
      const value = await admin.getByLabel('Secret', { exact: true }).inputValue();
      expect(value).toMatch(/^whsec_/);
      expect(value).not.toBe(secret);
      await expect.poll(() => historyHoldsPage(admin)).toBe(false);
      expect(await historyText(admin)).not.toContain(value);
    };
    await newSecret();
    await admin.getByRole('link', { name: 'Go to the webhook' }).click();
    await expect(admin).toHaveURL(new RegExp(`${hookPath}$`));
    await admin.goBack();
    await expect(admin).toHaveURL(new RegExp(`${hookPath}$`));
    await expect(hookHeading).toBeVisible();
    await expect(secretHeading).toHaveCount(0);
    await newSecret();
    await admin.reload();
    await expect(admin).toHaveURL(new RegExp(`${hookPath}$`));
    await expect(hookHeading).toBeVisible();
    await expect(secretHeading).toHaveCount(0);
    expect(problems).toEqual([]);
    await context.close();
  });
}

test('a new access token shows on a plain-HTTP site and stays out of the history', async ({ page }) => {
  const problems = watch(page);
  await logIn(page);
  await page.goto('/user/account');
  expect(await page.evaluate(() => window.isSecureContext)).toBe(false);
  await page.getByLabel('What it is for').fill(`Token ${test.info().project.name}`);
  await page.getByRole('button', { name: 'Create token' }).click();
  const field = page.getByLabel('New token');
  await expect(field).not.toHaveValue('');
  const token = await field.inputValue();
  // The page reloads its list of tokens after making one; that may write the history again.
  await page.waitForLoadState('networkidle');
  expect(await historyText(page)).not.toContain(token);
  expect(problems).toEqual([]);
});

test('a page that keeps a secret shows on its first load over plain HTTP', async ({ page }) => {
  const problems = watch(page);
  // No page that shows a secret answers a GET, so the server-rendered home page is made to
  // ask for an encrypted history, in the document, before the app reads it.
  await page.addInitScript(() => {
    if (window.location.pathname !== '/') return;
    const observer = new MutationObserver(() => {
      // The element of the app comes after the page data, so the data is complete.
      if (!document.getElementById('app')) return;
      observer.disconnect();
      const data = document.querySelector('script[data-page="app"]');
      const text = data?.textContent ?? '';
      if (data) data.textContent = text.replace('"encryptHistory":false', '"encryptHistory":true');
      (window as { changed?: boolean }).changed = text.includes('"encryptHistory":false');
    });
    observer.observe(document, { childList: true, subtree: true });
  });
  await page.goto('/');
  expect(await page.evaluate(() => (window as { changed?: boolean }).changed)).toBe(true);
  expect(await page.evaluate(() => window.isSecureContext)).toBe(false);
  await expect(page.locator('#app')).toHaveAttribute('data-server-rendered');
  await expect(page.getByRole('link', { name: 'Log in', exact: true })).toBeVisible();
  await page.waitForLoadState('networkidle');
  // Shown and hydrated, without a copy in the history.
  expect(await historyHoldsPage(page)).toBe(false);
  // Other pages are kept in the history as before.
  await page.getByRole('link', { name: 'Log in', exact: true }).click();
  await expect(page).toHaveURL(/\/user\/login$/);
  await expect.poll(() => historyHoldsPage(page)).toBe(true);
  // Going back fetches the home page again.
  await page.goBack();
  await expect(page).toHaveURL(/\/$/);
  await expect(page.getByLabel('Name or email address')).toHaveCount(0);
  await expect(page.getByRole('link', { name: 'Log in', exact: true })).toBeVisible();
  expect(problems).toEqual([]);
});

test('in a secure context the history of a secret page is encrypted', async ({ playwright }, info) => {
  expect(password, 'set ADMIN_PASSWORD').not.toBe('');
  const { viewport, colorScheme } = info.project.use;
  const baseURL = info.project.use.baseURL ?? process.env.BASE_URL ?? 'http://host.docker.internal:3100';
  // The site is only reached over plain HTTP here. This flag makes the browser treat its origin
  // as secure, as it would over HTTPS, which is the case this test is about. The headless shell
  // ignores the flag; the full Chromium in headless mode follows it.
  const browser = await playwright.chromium.launch({
    channel: 'chromium',
    args: [`--unsafely-treat-insecure-origin-as-secure=${new URL(baseURL).origin}`],
  });
  const page = await (await browser.newContext({ baseURL, viewport, colorScheme })).newPage();
  await logIn(page);
  // From here: this browser asks once for a /favicon.ico, which the site does not have.
  const problems = watch(page);
  expect(await page.evaluate(() => window.isSecureContext)).toBe(true);
  const label = `Hook secure-${info.project.name}`;
  await page.goto('/admin/config/add-webhook');
  await page.getByLabel('Name', { exact: true }).fill(label);
  await page.getByLabel('Address', { exact: true }).fill('https://1.1.1.1/hooks/drust');
  await page.getByRole('switch', { name: 'Send requests' }).click();
  await page.getByRole('button', { name: 'Add webhook' }).click();
  await expect(page.getByRole('heading', { name: `Secret of “${label}”` })).toBeVisible();
  const secret = await page.getByLabel('Secret', { exact: true }).inputValue();
  expect(secret).toMatch(/^whsec_/);
  // Inertia keeps the page in the history, encrypted.
  await expect
    .poll(() => page.evaluate(() => window.history.state?.page instanceof ArrayBuffer))
    .toBe(true);
  expect(await historyText(page)).not.toContain(secret);
  // The page throws the key away, so going back fetches the address again, which leads to the
  // empty form.
  await page.getByRole('link', { name: 'Go to the webhook' }).click();
  await expect(page).toHaveURL(/\/admin\/config\/webhooks\/\d+$/);
  const hookPath = new URL(page.url()).pathname;
  await page.goBack();
  await expect(page).toHaveURL(/\/admin\/config\/add-webhook$/);
  await expect(page.getByRole('heading', { name: 'Add a webhook' })).toBeVisible();
  // A new secret: going back to it shows the webhook's page, at its own address.
  await page.goForward();
  await expect(page).toHaveURL(new RegExp(`${hookPath}$`));
  await page.getByRole('button', { name: 'Make a new secret' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Make a new secret' }).click();
  await expect(page).toHaveURL(new RegExp(`${hookPath}/secret$`));
  await expect.poll(() => page.evaluate(() => window.history.state?.page instanceof ArrayBuffer)).toBe(true);
  await page.getByRole('link', { name: 'Go to the webhook' }).click();
  await page.goBack();
  await expect(page).toHaveURL(new RegExp(`${hookPath}$`));
  await expect(page.getByRole('heading', { name: label, exact: true })).toBeVisible();
  expect(problems).toEqual([]);
  await browser.close();
});
