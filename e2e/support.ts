import { appendFileSync, mkdirSync, readFileSync } from 'node:fs';
import AxeBuilder from '@axe-core/playwright';
import { expect, type Page, type TestInfo } from '@playwright/test';

/** The rules of WCAG 2.2, levels A and AA, that axe can check. */
export const WCAG_22_AA = ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'];

/**
 * Page components whose pages have not been rebuilt on the components yet.
 * Their problems are reported in a11y-report/ but do not fail the test. Take a
 * page out of the list when it is rebuilt; at the end the list is empty.
 */
const pending: string[] = JSON.parse(readFileSync(new URL('./a11y-pending.json', import.meta.url), 'utf8'));

/** The Inertia component of the page that is open. */
export async function componentOf(page: Page): Promise<string> {
  return page.evaluate(() => {
    const data = document.querySelector('script[data-page="app"]')?.textContent;
    try {
      return data ? (JSON.parse(data).component as string) : 'unknown';
    } catch {
      return 'unknown';
    }
  });
}

/**
 * Checks the open page against WCAG 2.2 AA with axe. Every problem goes into
 * a11y-report/<project>.jsonl; problems on pages that are not pending fail.
 */
export async function checkAccessibility(page: Page, label: string, info: TestInfo) {
  const results = await new AxeBuilder({ page }).withTags(WCAG_22_AA).analyze();
  const component = await componentOf(page);
  const problems = results.violations.map((violation) => ({
    rule: violation.id,
    impact: violation.impact,
    help: violation.help,
    nodes: violation.nodes.slice(0, 5).map((node) => ({
      target: node.target.join(' '),
      summary: node.failureSummary,
    })),
  }));
  if (problems.length) {
    mkdirSync('a11y-report', { recursive: true });
    const line = { project: info.project.name, label, url: page.url(), component, problems };
    appendFileSync(`a11y-report/${info.project.name}.jsonl`, `${JSON.stringify(line)}\n`);
  }
  if (pending.includes(component)) return;
  const summary = problems.map(
    ({ rule, help, nodes }) => `${rule}: ${help}\n${nodes.map(({ target }) => `    ${target}`).join('\n')}`,
  );
  expect(summary, `${label} (${component}) has accessibility problems`).toEqual([]);
}
