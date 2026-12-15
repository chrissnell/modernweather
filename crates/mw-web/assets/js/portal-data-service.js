// Weather Portal Data Service
// Every station the portal serves and their latest readings, from the data API
// v2 in the portal website's units: two requests, whatever the station count.

const PortalDataService = {
    endpoints: {
        stations: '/data/v2/stations',
        readings: '/data/v2/readings',
        metrics: '/data/v2/metrics'
    },

    catalogue: null,

    async fetchJson(url) {
        const response = await fetch(url);
        if (!response.ok) {
            throw new Error(`${url} answered ${response.status}`);
        }
        return response.json();
    },

    // Unit labels, fetched once; a page without them shows the unit codes.
    async fetchCatalogue() {
        if (this.catalogue) return this.catalogue;
        try {
            this.catalogue = await this.fetchJson(this.endpoints.metrics);
        } catch (error) {
            console.error('Error fetching the unit labels:', error);
        }
        return this.catalogue;
    },

    // The portal's view of a station: its place, the server's status, and its
    // latest values with their units and labels.
    toStations(stationsBody, readingsBody, catalogue) {
        if (!stationsBody || !Array.isArray(stationsBody.stations)) return [];
        const readings = new Map();
        if (readingsBody && Array.isArray(readingsBody.readings)) {
            readingsBody.readings.forEach(r => readings.set(r.station, r));
        }
        return stationsBody.stations.map(s => {
            const reading = readings.get(s.id) || null;
            const units = (reading && reading.units) || {};
            const labels = {};
            Object.keys(units).forEach(key => {
                labels[key] = WeatherUtils.labelFor(catalogue, units[key]);
            });
            return {
                id: s.id,
                name: s.name,
                latitude: s.location ? s.location.latitude : null,
                longitude: s.location ? s.location.longitude : null,
                enabled: s.enabled,
                status: s.status,
                lastUpdate: s.last_reading ? new Date(s.last_reading) : null,
                metrics: s.metrics || [],
                website: s.website || null,
                weather: reading ? reading.values : null,
                units,
                labels
            };
        });
    },

    // Combined method to fetch all stations and their weather data
    async fetchAllStationData() {
        try {
            const [stations, readings, catalogue] = await Promise.all([
                this.fetchJson(this.endpoints.stations),
                this.fetchJson(this.endpoints.readings),
                this.fetchCatalogue()
            ]);
            return this.toStations(stations, readings, catalogue);
        } catch (error) {
            console.error('Error loading station data:', error);
            throw error;
        }
    }
};

// Export for use in other modules
if (typeof module !== 'undefined' && module.exports) {
    module.exports = PortalDataService;
}
