import { test, expect } from './fixtures';

/**
 * `System → Traffic`: a request to the public listener shows up live, under the visitor's
 * forwarded address, and the type filter hides it.
 *
 * Sent from 127.0.0.1, which is a private peer, so its `CF-Connecting-IP` is believed --
 * the same path a request through a Cloudflare Tunnel takes.
 */
const PUBLIC = `http://127.0.0.1:${Number(process.env.MW_E2E_PUBLIC_PORT ?? 8080)}`;

test('a public request appears live and the type filter hides it', async ({ signedIn, page }) => {
  void signedIn;
  await page.goto('/system/traffic');
  await expect(page.getByRole('heading', { name: 'Traffic', level: 1 })).toBeVisible();
  const indicator = page.getByRole('status', { name: 'Connection' });
  await expect(indicator).toHaveText(/^Live$/, { timeout: 30_000 });

  // A path nothing claims: the listener's own 404, which the page counts as website traffic.
  const probe = '/e2e-traffic-probe';
  const res = await page.request.get(`${PUBLIC}${probe}?key=secret`, {
    headers: { 'CF-Connecting-IP': '198.51.100.7' }
  });
  expect(res.status()).toBe(404);

  const list = page.getByRole('log', { name: 'Traffic' });
  const row = list.locator('.row', { hasText: probe });
  await expect(row).toBeVisible();
  await expect(row).toContainText('198.51.100.7');
  await expect(row).toContainText('404');
  // The query string is never recorded.
  await expect(list).not.toContainText('secret');

  await page.getByRole('button', { name: 'Website' }).click();
  await expect(row).toHaveCount(0);
});
