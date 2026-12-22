// Every row of INVENTORY.md, on the made-up station in mock/server.ts.
import { expect, test, type Page } from '@playwright/test';
import { urls } from '../../playwright.config';

// Nothing leaves the machine: the radar's tiles and map style are the outside world's, and a
// test that depends on them fails when they do.
test.beforeEach(async ({ page }) => {
  await page.route(/^https?:\/\/(?!localhost[:/])/, (route) => route.abort());
});

async function open(page: Page, url: string) {
  await page.goto(url);
  await expect(page.locator('.live')).toContainText('Live');
}

const section = (page: Page, title: string) =>
  page.locator('section').filter({ has: page.getByRole('heading', { name: title, exact: true }) });

test.describe('a station with snow and air-quality stations', () => {
  test('the header, now and wind', async ({ page }) => {
    await open(page, urls.full);
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Gold Hill Weather');
    await expect(page.locator('.battery')).toContainText(/Station battery 1\d\.\d V (Good|Fair|Low)/);
    await expect(page).toHaveTitle(/Weather Station/);

    const now = page.locator('#now');
    await expect(now).toContainText(/\d+°/);
    await expect(now).toContainText(/Feels like -?\d+°/);
    await expect(now).toContainText(/Today -?\d+° \/ -?\d+°/);
    for (const label of ['Humidity', 'Dew point', 'Barometer', 'Solar', 'Sunrise · sunset']) {
      await expect(now.getByText(label, { exact: true })).toBeVisible();
    }
    await expect(now).toContainText(/Waxing Gibbous, 78% lit,\s+10 days old/);
    await expect(now).toContainText(/From [NESW]{1,3} \d+° · Gusts \d+ MPH/);
    await expect(now.getByRole('img', { name: /wind/i })).toBeVisible();
  });

  test('the forecast, both ranges', async ({ page }) => {
    await open(page, urls.full);
    const forecast = page.locator('#forecast');
    await expect(forecast).toContainText('Today');
    await expect(forecast).toContainText(/Tomorrow|Tmrw/);
    await expect(forecast).toContainText(/Next \w{3}|\w{3}/);
    await expect(forecast).toContainText('70%');
    await expect(forecast).toContainText(/3\.0″/);
    await expect(forecast).toContainText(/Forecast updated \d/);
    await expect(forecast.locator('h2')).not.toHaveText('Forecast');

    await forecast.getByRole('button', { name: '24 hours' }).click();
    await expect(forecast.getByRole('button', { name: '24 hours' })).toHaveAttribute('aria-pressed', 'true');
    await expect(forecast).toContainText(/\d{1,2} ?(AM|PM)/i);
  });

  test('alerts open to their details', async ({ page }) => {
    await open(page, urls.full);
    const alerts = page.getByRole('region', { name: 'Weather alerts' });
    await expect(alerts.getByText('High Wind Warning', { exact: true })).toBeVisible();
    await expect(alerts.getByText('Winter Weather Advisory', { exact: true })).toBeVisible();
    await expect(alerts).toContainText(/until \d/);
    await expect(alerts).toContainText(/from \w{3} \d/);

    await alerts.getByText('Winter Weather Advisory', { exact: true }).click();
    await expect(alerts).toContainText(/Starts \d{1,2}(:\d{2})? (AM|PM)/);
    await expect(alerts).toContainText('From the National Weather Service, Boulder · issued');
    for (const label of ['What', 'Where', 'When', 'Impacts', 'What to do']) {
      await expect(alerts.getByRole('term').filter({ hasText: new RegExp(`^${label}$`) })).toBeVisible();
    }
    await alerts.getByText('Full text from the National Weather Service').first().click();
    await expect(alerts).toContainText('WINTER WEATHER ADVISORY IN EFFECT');

    await alerts.getByText('High Wind Warning', { exact: true }).click();
    await expect(alerts).toContainText('Damaging winds could blow down trees');
  });

  test('snow, rain and air quality', async ({ page }) => {
    await open(page, urls.full);
    const groups: [string, string[]][] = [
      ['Snow', ['On the ground', '24 hours', '72 hours', 'Storm', 'Season', 'Rate']],
      ['Rain', ['Today', 'Rate', 'Storm', '24 hours', '48 hours', '72 hours']],
      ['Air quality', ['PM2.5', 'PM10', 'PM1.0', 'CO₂', 'TVOC index', 'NOx index']]
    ];
    for (const [title, labels] of groups) {
      const s = section(page, title);
      for (const label of labels) await expect(s.getByText(label, { exact: true })).toBeVisible();
    }
    await expect(section(page, 'Air quality')).toContainText(/Good|Excellent|Moderate|Fair/);
  });

  test('radar controls', async ({ page }) => {
    await open(page, urls.full);
    const radar = section(page, 'Radar');
    await radar.scrollIntoViewIfNeeded();
    await expect(radar.getByRole('button', { name: /play/i })).toBeVisible();
    await expect(radar.getByRole('button', { name: /latest/i })).toBeVisible();
    await expect(radar.getByRole('slider')).toBeVisible();
    await expect(radar.getByText('Legend')).toBeVisible();
  });

  test('every chart, and the ranges', async ({ page }) => {
    await open(page, urls.full);
    await page.locator('#charts').scrollIntoViewIfNeeded();
    const titles = [
      'Temperature', 'Wind speed', 'Wind direction', 'Humidity', 'Barometer', 'Rainfall', 'Solar',
      'Station battery', 'Snow depth', 'PM2.5', 'PM10', 'CO₂', 'TVOC index', 'NOx index'
    ];
    const charts = page.locator('#charts figure');
    await expect(charts).toHaveCount(titles.length);
    for (const t of titles) await expect(page.locator('#charts figcaption .title', { hasText: new RegExp(`^${t}$`) })).toBeVisible();
    // The direction chart's readout gives the speed in its own unit, not the direction's.
    const direction = charts.filter({ hasText: 'Wind direction' });
    await direction.locator('.plot').hover();
    await expect(direction.locator('figcaption .value')).toHaveText(/from [NESW]{1,3} \(\d+°\), \d+\.\d mph$/);
    for (const range of ['24 hours', '72 hours', '7 days', '30 days', '1 year']) {
      await page.locator('#charts').getByRole('button', { name: range }).click();
      await expect(charts).toHaveCount(titles.length);
    }
  });

  test('every all-time record, with its time', async ({ page }) => {
    await open(page, urls.full);
    const almanac = page.locator('#almanac');
    await almanac.scrollIntoViewIfNeeded();
    const labels = [
      'Highest temperature', 'Lowest temperature', 'Strongest wind', 'Most rain in an hour',
      'Most rain in a day', 'Lowest barometer', 'Strongest sun', 'Lowest humidity', 'Deepest snow',
      'Most snow in an hour', 'Most snow in a day', 'Highest PM2.5', 'Highest PM10', 'Highest CO₂',
      'Highest TVOC index', 'Highest AQI (PM2.5)'
    ];
    for (const l of labels) await expect(almanac.getByText(l, { exact: true })).toBeVisible();
    await expect(almanac).toContainText(/61\.3 mph\s*from W/);
    await expect(almanac.locator('.when').first()).toHaveText(/^\w{3} \d{1,2}, \d{4}, \d{1,2}:\d{2} (AM|PM)$/);
  });

  test('the sections are one tap away', async ({ page, isMobile }) => {
    await open(page, urls.full);
    await page.mouse.wheel(0, 1600);
    const nav = isMobile ? page.locator('nav.tabs') : page.locator('.bar nav');
    await expect(nav).toBeVisible();
    await nav.getByRole('link', { name: 'Records' }).click();
    await expect(page.locator('#almanac')).toBeInViewport();
  });
  for (const width of [320, 375, undefined]) {
    test(`nothing is wider than the screen${width ? ` at ${width}px` : ''}`, async ({ page }) => {
      if (width) await page.setViewportSize({ width, height: 800 });
      await open(page, urls.full);
      for (const id of ['now', 'forecast', 'charts', 'almanac']) {
        await page.locator(`#${id}`).scrollIntoViewIfNeeded();
        const [scroll, client] = await page.evaluate(() => [
          document.documentElement.scrollWidth,
          document.documentElement.clientWidth
        ]);
        expect(scroll, `the page scrolls sideways near #${id}`).toBeLessThanOrEqual(client);
      }
    });
  }
});

test.describe('a weather station on its own', () => {
  test('hides what it does not have', async ({ page }) => {
    await open(page, urls.calm);
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Lyons Weather');
    await expect(page.getByRole('region', { name: 'Weather alerts' })).toHaveCount(0);
    await expect(section(page, 'Air quality')).toHaveCount(0);
    await expect(section(page, 'Rain')).toBeVisible();
    // Its own snow depth sensor still shows.
    await expect(section(page, 'Snow')).toBeVisible();
    await page.locator('#charts').scrollIntoViewIfNeeded();
    await expect(page.locator('#charts figure')).toHaveCount(9);
  });
});

test.describe('a station whose server is down', () => {
  test('says so plainly', async ({ page }) => {
    await page.goto(urls.down);
    await expect(page.getByRole('heading', { name: 'This weather station is not answering' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Try again' })).toBeVisible();
  });
});
