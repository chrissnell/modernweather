// The portal's data, over the same WeatherData service the station page reads. The portal's
// plain scripts call `window.PortalData.fetchAllStationData()`; this module runs before
// their DOMContentLoaded start.
import { api } from './lib/api';
import { toPortalStations, type PortalStation } from './lib/portal';

let unitLabels: Promise<Record<string, string>> | null = null;

// Fetched once. A page without them shows unit codes rather than failing.
function labels(): Promise<Record<string, string>> {
  unitLabels ??= api.getCatalog({}).then(
    (c) => Object.fromEntries(Object.entries(c.units).map(([code, u]) => [code, u.label])),
    (error: unknown) => {
      console.error('Error fetching the unit labels:', error);
      unitLabels = null;
      return {};
    }
  );
  return unitLabels;
}

async function fetchAllStationData(): Promise<PortalStation[]> {
  const [stations, readings, catalogue] = await Promise.all([
    api.listStations({}),
    api.getReadings({}),
    labels()
  ]);
  return toPortalStations(stations.stations, readings.readings, catalogue);
}

declare global {
  interface Window {
    PortalData: { fetchAllStationData: typeof fetchAllStationData };
  }
}

window.PortalData = { fetchAllStationData };
