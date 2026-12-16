// Weather Portal Utility Functions
// Pure utility functions for formatting, calculations, and data processing

const PortalUtils = {
    // Popup values, labelled with the catalogue label for the unit served.
    formatTemperature(temp, label) {
        return temp != null ? `${Math.round(parseFloat(temp))}${label || ''}` : '--';
    },

    formatHumidity(humidity) {
        return humidity != null ? `${Math.round(parseFloat(humidity))}%` : '--';
    },

    formatPressure(pressure, label, unitCode) {
        if (pressure == null) return '--';
        return `${parseFloat(pressure).toFixed(WeatherUtils.places(unitCode, 2))} ${label || ''}`.trim();
    },

    formatWindSpeed(speed, label) {
        return speed != null ? `${Math.round(parseFloat(speed))} ${label || ''}`.trim() : '--';
    },

    // Wind direction calculations
    getWindDirection(weatherData) {
        if (weatherData && weatherData.wind_dir != null) {
            return parseFloat(weatherData.wind_dir);
        }
        return null;
    },

    getWindDirectionText(weatherData) {
        const dir = this.getWindDirection(weatherData);
        return dir === null ? '--' : WeatherUtils.cardinal(dir);
    },

    // Which stations each tab shows, from what each station reports.
    isSnowGauge(station) {
        return Array.isArray(station.metrics) && station.metrics.includes('snow_depth');
    },

    isWeatherStation(station) {
        return Array.isArray(station.metrics) && station.metrics.includes('out_temp');
    },

    isAirQualityStation(station) {
        return !!station && Array.isArray(station.metrics) && station.metrics.includes('pm25');
    },

    // A station whose current reading says nothing of its kind: one that is offline
    // with no reading, has never reported, or whose thermometer dropped out.
    isUnclassified(station) {
        return !this.isWeatherStation(station) && !this.isSnowGauge(station) &&
            !this.isAirQualityStation(station);
    },

    // An unclassified station stays on the weather tabs, so its marker still shows its
    // status rather than vanishing.
    stationsForTab(stations, tab) {
        if (tab === 'snow') return stations.filter(s => this.isSnowGauge(s));
        if (tab === 'airquality') return stations.filter(s => this.isAirQualityStation(s));
        return stations.filter(s => this.isWeatherStation(s) || this.isUnclassified(s));
    },

    // The metric each tab shows.
    TAB_METRICS: {
        temperature: 'out_temp',
        humidity: 'out_humidity',
        rainfall: 'rain_today',
        snow: 'snow_depth',
        barometer: 'barometer',
        wind: 'wind_speed'
    },

    unitCodeFor(station, dataType) {
        const key = this.TAB_METRICS[dataType];
        return (key && station.units && station.units[key]) || null;
    },

    // Data value extraction
    getDataValue(station, dataType) {
        const weather = station.weather;
        if (!weather) return null;

        if (dataType === 'airquality') {
            if (!this.isAirQualityStation(station)) return null;
            // The higher of the PM2.5 and PM10 AQI
            const pm25 = weather.aqi_pm25 != null ? parseFloat(weather.aqi_pm25) : null;
            const pm10 = weather.aqi_pm10 != null ? parseFloat(weather.aqi_pm10) : null;
            if (pm25 === null && pm10 === null) return null;
            if (pm25 !== null && pm10 !== null) return Math.max(pm25, pm10);
            return pm25 !== null ? pm25 : pm10;
        }

        const key = this.TAB_METRICS[dataType];
        return key && weather[key] != null ? parseFloat(weather[key]) : null;
    },

    // The marker's text. Inches keep their inch mark; other lengths carry their unit.
    formatDataValue(value, dataType, unitCode) {
        if (value === null || value === undefined) return '--';
        const length = (decimals) => (unitCode === 'in' || !unitCode
            ? `${value.toFixed(decimals)}"` : `${value.toFixed(decimals)}${unitCode}`);
        
        switch (dataType) {
            case 'temperature':
                return `${Math.round(value)}`;
            case 'humidity':
                return `${Math.round(value)}%`;
            case 'rainfall':
                return length(1);
            case 'snow':
                return unitCode === 'cm' || unitCode === 'mm' ? length(0) : length(1);
            case 'barometer':
                return value.toFixed(unitCode === 'inHg' || !unitCode ? 1 : (unitCode === 'kPa' ? 1 : 0));
            case 'wind':
                return `${Math.round(value)}`;
            case 'airquality':
                return `${Math.round(value)}`;
            default:
                return '--';
        }
    },

    // Color calculation functions
    // Colour scales are in US units; a value in any other unit converts in first.
    getDataColor(value, dataType, unitCode) {
        if (value === null || value === undefined) return '#7f8c8d'; // Gray for no data
        value = WeatherUtils.toUs(value, unitCode);
        
        switch (dataType) {
            case 'temperature':
                return this.getTemperatureColor(value);
            case 'humidity':
                return this.getHumidityColor(value);
            case 'rainfall':
                return this.getRainfallColor(value);
            case 'snow':
                return this.getSnowColor(value);
            case 'barometer':
                return this.getBarometerColor(value);
            case 'wind':
                return this.getWindColor(value);
            case 'airquality':
                return this.getAirQualityColor(value);
            default:
                return '#3498db'; // Default blue
        }
    },

    getTemperatureColor(temp) {
        if (temp >= 90) return '#8b0000'; // Dark red
        if (temp >= 80) return '#b22222'; // Fire brick
        if (temp >= 70) return '#cd5c5c'; // Indian red
        if (temp >= 60) return '#ffa500'; // Orange
        if (temp >= 50) return '#3498db'; // Blue
        if (temp >= 40) return '#2980b9'; // Darker blue
        if (temp >= 30) return '#1f4e79'; // Dark blue
        if (temp >= 20) return '#0f2e50'; // Very dark blue
        return '#4b0082'; // Indigo (very cold)
    },

    getHumidityColor(humidity) {
        if (humidity >= 80) return '#8b0000'; // Dark red
        if (humidity >= 70) return '#b22222'; // Fire brick
        if (humidity >= 60) return '#cd5c5c'; // Indian red
        if (humidity >= 50) return '#ffa500'; // Orange
        if (humidity >= 40) return '#3498db'; // Blue
        return '#2980b9'; // Darker blue for low humidity
    },

    getRainfallColor(rainfall) {
        if (rainfall >= 2.0) return '#8b0000'; // Dark red
        if (rainfall >= 1.5) return '#b22222'; // Fire brick
        if (rainfall >= 1.0) return '#cd5c5c'; // Indian red
        if (rainfall >= 0.5) return '#ffa500'; // Orange
        if (rainfall >= 0.1) return '#3498db'; // Blue
        return '#2980b9'; // Darker blue for no rain
    },

    getSnowColor(snowDepth) {
        if (snowDepth >= 24) return '#8b0000'; // Dark red
        if (snowDepth >= 18) return '#b22222'; // Fire brick
        if (snowDepth >= 12) return '#cd5c5c'; // Indian red
        if (snowDepth >= 6) return '#ffa500'; // Orange
        if (snowDepth >= 1) return '#3498db'; // Blue
        return '#2980b9'; // Darker blue for no snow
    },

    getBarometerColor(pressure) {
        // Lower pressure = darker red (storm conditions)
        // Normal pressure is around 29.92 inHg
        if (pressure <= 29.50) return '#8b0000'; // Dark red (very low)
        if (pressure <= 29.70) return '#b22222'; // Fire brick (low)
        if (pressure <= 29.85) return '#cd5c5c'; // Indian red (below normal)
        if (pressure <= 30.00) return '#3498db'; // Blue (normal)
        if (pressure <= 30.15) return '#2980b9'; // Darker blue (above normal)
        return '#1f4e79'; // Dark blue (high pressure)
    },

    getWindColor(windSpeed) {
        if (windSpeed >= 40) return '#8b0000'; // Dark red (very high)
        if (windSpeed >= 30) return '#b22222'; // Fire brick (high)
        if (windSpeed >= 20) return '#cd5c5c'; // Indian red (moderate-high)
        if (windSpeed >= 15) return '#ffa500'; // Orange (moderate)
        if (windSpeed >= 10) return '#3498db'; // Blue (light)
        if (windSpeed >= 5) return '#2980b9'; // Darker blue (very light)
        return '#1f4e79'; // Dark blue (calm)
    },

    // A station's wind speed in mph, for the colour scales.
    toUsSpeed(station) {
        const speed = station.weather && station.weather.wind_speed;
        return speed != null ? WeatherUtils.toUs(parseFloat(speed), station.units && station.units.wind_speed) : 0;
    },

    getWindTriangleColor(windSpeed) {
        // Return contrasting triangle color based on wind speed circle color
        if (windSpeed >= 40) return '#00ff7f'; // Bright green (contrasts with dark red)
        if (windSpeed >= 30) return '#00bfff'; // Deep sky blue (contrasts with fire brick)
        if (windSpeed >= 20) return '#ffffff'; // White (contrasts with indian red)
        if (windSpeed >= 15) return '#1f4e79'; // Dark blue (contrasts with orange)
        if (windSpeed >= 10) return '#ff6b35'; // Orange (contrasts with blue)
        if (windSpeed >= 5) return '#ff6b35'; // Orange (contrasts with darker blue)
        return '#ff6b35'; // Orange (contrasts with dark blue - calm)
    },

    getAirQualityColor(aqi) {
        // Solarized color scheme for AQI
        if (aqi <= 50) return '#859900'; // Solarized green - Good
        if (aqi <= 100) return '#b58900'; // Solarized yellow - Moderate  
        if (aqi <= 150) return '#cb4b16'; // Solarized orange - Unhealthy for Sensitive Groups
        if (aqi <= 200) return '#dc322f'; // Solarized red - Unhealthy
        if (aqi <= 300) return '#d33682'; // Solarized magenta - Very Unhealthy
        return '#6c71c4'; // Solarized violet - Hazardous
    },

    // Station status, as the server computes it: online, stale or offline.
    statusClass(status) {
        if (status === 'online') return 'online';
        if (status === 'stale') return 'warning';
        return 'error';
    },

    getStatusText(station) {
        if (station.status === 'online') return 'Online';
        if (station.status === 'stale') return 'Stale data';
        return 'Offline';
    },

    getMarkerClass(station, currentDisplayType) {
        const status = this.statusClass(station.status);
        if (status !== 'online') return status;
        const dataValue = this.getDataValue(station, currentDisplayType);
        return dataValue === null || dataValue === undefined ? 'no-data' : status;
    }
};

// Make PortalUtils globally accessible
if (typeof window !== 'undefined') {
    window.PortalUtils = PortalUtils;
}

// Export for use in other modules (Node.js environments)
if (typeof module !== 'undefined' && module.exports) {
    module.exports = PortalUtils;
}
