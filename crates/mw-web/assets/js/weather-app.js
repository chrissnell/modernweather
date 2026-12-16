// Weather Dashboard Application Module
// This is the main application that uses all the refactored modules

const WeatherApp = (function() {
    'use strict';
    
    // Configuration, read from the inline <script id="mw-config"> block the page carries.
    //
    // This module used to be a Go text/template and this object literal used to be
    // generated (DESIGN.md D-38). text/template has no JavaScript context awareness, so a
    // station name containing an apostrophe broke the page and one containing `';alert(1);//`
    // executed. The nine values are now delivered as JSON through a <script
    // type="application/json"> block -- the pattern the radar module already used -- and
    // reach this object through a JSON parser instead of a code generator
    // (service-architecture.md D-79, D-80).
    //
    // Inline rather than a fetch: this module is synchronous, and an await at module
    // initialisation would add a round trip and an ordering bug to a page that is
    // supposed to be unchanged. GET /config.json serves the same payload for anything else
    // that wants it.
    const config = (() => {
        const block = document.getElementById('mw-config');
        const values = block ? JSON.parse(block.textContent) : {};
        return Object.assign({}, values, {
            debug: new URLSearchParams(window.location.search).get('debug') === '1'
        });
    })();
    
    // Application state
    let state = {
        currentRange: '24h',
        currentForecastType: 'week',
        // The newest reading's time, while the last refresh succeeded; it ages the indicator.
        readingTime: null,
        liveDataTimer: null,
        updateTimerInterval: null,
        chartRefreshTimer: null,
        alertsTimer: null,
        almanacTimer: null,
        // Station ids for the v2 API, resolved from GET /data/v2/stations.
        ids: { primary: config.stationID || null, snow: null, airQuality: null },
        timeZone: null,
        catalogue: null,
        sky: {}
    };
    
    // Constants
    const INTERVALS = {
        LIVE_DATA: 3500,
        CHART_REFRESH: 300000,
        FORECAST_REFRESH: 4 * 60 * 60 * 1000,
        ALMANAC_REFRESH: 60 * 60 * 1000
    };
    
    const CHART_RANGES = {
        '24h': 24,
        '72h': 72,
        '7d': 168,
        '30d': 744,
        '1y': 8760
    };
    
    // Initialize the application
    const init = () => {
        if (config.debug) console.log('Initializing Weather App with config:', config);
        
        // Set up event listeners
        setupEventListeners();
        
        // Initialize air quality tooltips if air quality is enabled
        if (config.airQualityEnabled) {
            WeatherDOM.initializeTooltips();
        }
        
        // Start timers
        startTimers();
        
        // Load initial data
        loadInitialData();

        // Weather alerts (only if Aeris Weather is enabled). The script is injected rather
        // than listed in the page so the HTML stays identical to the Go recording.
        if (config.aerisWeatherEnabled) {
            loadAlerts();
        }
        
        // Set up cleanup handlers
        setupCleanupHandlers();
    };
    
    // Set up event listeners
    const setupEventListeners = () => {
        // Chart tab listeners
        document.querySelectorAll('.chart-tab').forEach(tab => {
            tab.addEventListener('click', handleChartTabClick);
        });
        
        // Forecast tab listeners (only if Aeris Weather is enabled)
        if (config.aerisWeatherEnabled) {
            document.querySelectorAll('.forecast-tab').forEach(tab => {
                tab.addEventListener('click', handleForecastTabClick);
            });
        }
    };

    // Load weather-alerts.js and start its five-minute refresh
    const loadAlerts = () => {
        const script = document.createElement('script');
        script.src = 'js/weather-alerts.js';
        script.onload = () => {
            state.alertsTimer = WeatherAlerts.start({
                stationId: config.stationID,
                fetchAlerts: WeatherDataService.fetchAlerts
            });
        };
        script.onerror = () => console.error('Failed to load js/weather-alerts.js');
        document.head.appendChild(script);
    };
    
    // Handle chart tab clicks
    const handleChartTabClick = (event) => {
        const range = event.currentTarget.dataset.range;
        if (range && range !== state.currentRange) {
            switchChartRange(range);
        }
    };
    
    // Handle forecast tab clicks
    const handleForecastTabClick = (event) => {
        const forecastType = event.currentTarget.dataset.forecastType;
        if (forecastType && forecastType !== state.currentForecastType) {
            switchForecastType(forecastType);
        }
    };
    
    // Switch chart range
    const switchChartRange = async (range) => {
        state.currentRange = range;
        WeatherDOM.switchChartRange(range);
        
        // Clear existing charts
        WeatherCharts.destroyAllCharts();
        
        // Load new charts
        await loadChartsForRange(range);
    };
    
    // Switch forecast type
    const switchForecastType = (type) => {
        state.currentForecastType = type;
        WeatherDOM.switchForecastType(type);
    };
    
    // Start timers
    const startTimers = () => {
        // Live data refresh timer
        state.liveDataTimer = setInterval(refreshLiveData, INTERVALS.LIVE_DATA);

        // Update timer (for "last updated X seconds ago")
        state.updateTimerInterval = setInterval(() => {
            if (state.readingTime != null) showReadingAge();
        }, 1000);
    };

    // Load almanac data: records, and the sun and moon the live cards show
    const loadAlmanac = async () => {
        if (state.ids.primary == null) return;
        try {
            const almanac = await WeatherDataService.fetchAlmanac(state.ids.primary);
            if (!almanac) return;
            state.sky = WeatherDataService.processSky(almanac, state.timeZone);
            updateAlmanacDisplay(almanac.records || {}, almanac.units || {});
            WeatherDOM.updateAlmanacUnits(almanac.units, state.catalogue);
        } catch (error) {
            if (config.debug) console.error('Error loading almanac data:', error);
        }
    };

    // Update almanac display
    const updateAlmanacDisplay = (almanac, units) => {
        // Helper function to format timestamp
        const formatTimestamp = (timestamp) => {
            if (!timestamp) return '--';
            const date = new Date(timestamp);
            return date.toLocaleString('en-US', {
                month: 'short',
                day: 'numeric',
                year: 'numeric',
                hour: 'numeric',
                minute: '2-digit',
                hour12: true
            });
        };

        // Helper function to get wind direction from degrees
        const getWindDirection = (degrees) => {
            if (degrees === null || degrees === undefined) return '--';
            const directions = ['N', 'NNE', 'NE', 'ENE', 'E', 'ESE', 'SE', 'SSE', 'S', 'SSW', 'SW', 'WSW', 'W', 'WNW', 'NW', 'NNW'];
            const index = Math.round(degrees / 22.5) % 16;
            return `${directions[index]} (${Math.round(degrees)}°)`;
        };

        // Helper function to update metric
        const updateMetric = (valueId, timeId, record, precision = 1, key = null) => {
            const valueEl = document.getElementById(valueId);
            const timeEl = document.getElementById(timeId);

            if (valueEl && record && record.value != null) {
                const places = key ? WeatherUtils.places(units[key], precision) : precision;
                valueEl.textContent = record.value.toFixed(places);
            }
            if (timeEl && record) {
                timeEl.textContent = formatTimestamp(record.time);
            }
        };

        // Update basic metrics
        updateMetric('almanac-high-temp', 'almanac-high-temp-time', almanac.high_temp);
        updateMetric('almanac-low-temp', 'almanac-low-temp-time', almanac.low_temp);
        updateMetric('almanac-max-rain-hour', 'almanac-max-rain-hour-time', almanac.max_rain_hour, 2, 'max_rain_hour');
        updateMetric('almanac-max-rain-day', 'almanac-max-rain-day-time', almanac.max_rain_day, 2, 'max_rain_day');
        updateMetric('almanac-low-baro', 'almanac-low-baro-time', almanac.low_barometer, 2, 'low_barometer');
        updateMetric('almanac-high-solar', 'almanac-high-solar-time', almanac.high_solar, 0);
        updateMetric('almanac-low-humidity', 'almanac-low-humidity-time', almanac.low_humidity, 0);

        // Update wind with direction
        if (almanac.high_wind_speed) {
            const windValueEl = document.getElementById('almanac-high-wind');
            const windDirEl = document.getElementById('almanac-high-wind-dir');
            const windTimeEl = document.getElementById('almanac-high-wind-time');

            if (windValueEl && almanac.high_wind_speed.value != null) {
                windValueEl.textContent = almanac.high_wind_speed.value.toFixed(1);
            }
            if (windDirEl && almanac.high_wind_speed.wind_dir != null) {
                windDirEl.textContent = `from ${getWindDirection(almanac.high_wind_speed.wind_dir)}`;
            }
            if (windTimeEl) windTimeEl.textContent = formatTimestamp(almanac.high_wind_speed.time);
        }

        // Update snow metrics if enabled
        if (config.snowEnabled) {
            updateMetric('almanac-deepest-snow', 'almanac-deepest-snow-time', almanac.deepest_snow, 1);
            updateMetric('almanac-max-snow-hour', 'almanac-max-snow-hour-time', almanac.max_snow_hour, 1);
            updateMetric('almanac-max-snow-day', 'almanac-max-snow-day-time', almanac.max_snow_day, 1);
        }

        // Update air quality metrics if enabled
        if (config.airQualityEnabled) {
            updateMetric('almanac-high-pm25', 'almanac-high-pm25-time', almanac.high_pm25, 1);
            updateMetric('almanac-high-pm10', 'almanac-high-pm10-time', almanac.high_pm10_in, 1);
            updateMetric('almanac-high-co2', 'almanac-high-co2-time', almanac.high_co2, 0);
            updateMetric('almanac-high-tvoc', 'almanac-high-tvoc-time', almanac.high_tvoc, 0);
            updateMetric('almanac-high-aqi-pm25', 'almanac-high-aqi-pm25-time', almanac.high_aqi_pm25, 0);
            updateMetric('almanac-high-aqi-pm10', 'almanac-high-aqi-pm10-time', almanac.high_aqi_pm10, 0);
        }
    };

    // Resolve the station ids from GET /data/v2/stations (the snow and air-quality
    // stations are named in the config block), and load the unit labels.
    const loadStations = async () => {
        try {
            const [stations, catalogue] = await Promise.all([
                WeatherDataService.fetchStations(),
                WeatherDataService.fetchCatalogue()
            ]);
            state.catalogue = catalogue;
            if (!stations) return;
            if (!WeatherDataService.findStation(stations, state.ids.primary)) {
                state.ids.primary = WeatherDataService.findStationId(stations, config.pullFromDevice);
            }
            if (config.snowEnabled) {
                state.ids.snow = WeatherDataService.findStationId(stations, config.snowDevice);
            }
            if (config.airQualityEnabled) {
                state.ids.airQuality = WeatherDataService.findStationId(stations, config.airQualityDevice)
                    || config.airQualityDeviceID || null;
            }
            const primary = WeatherDataService.findStation(stations, state.ids.primary);
            state.timeZone = primary ? primary.timezone : null;
            if (config.debug) console.log('Station ids:', state.ids);
        } catch (error) {
            if (config.debug) console.error('Error loading stations:', error);
        }
    };

    // Load initial data
    const loadInitialData = async () => {
        // First, resolve the station ids and the unit labels
        await loadStations();

        // The almanac carries the sun and moon the live cards show
        await loadAlmanac();
        state.almanacTimer = setInterval(loadAlmanac, INTERVALS.ALMANAC_REFRESH);

        // Load the rest in parallel for faster initial load
        const promises = [
            refreshLiveData(),
            loadChartsForRange(state.currentRange)
        ];

        // Add forecast promises if Aeris Weather is enabled
        if (config.aerisWeatherEnabled) {
            promises.push(refreshWeekForecast());
            promises.push(refreshDayForecast());
        }

        // Wait for all data to load in parallel
        await Promise.all(promises);
    };
    
    // Live or stale by the reading's own time, not by when it was fetched.
    const showReadingAge = () => {
        const { live, ageSeconds } = WeatherDataService.liveState({ time: state.readingTime });
        WeatherDOM.updateLiveIndicator(live ? 'live' : 'stale', ageSeconds);
    };

    const liveFailed = () => {
        state.readingTime = null;
        WeatherDOM.updateLiveIndicator('failed');
    };

    // Refresh live data
    const refreshLiveData = async () => {
        try {
            const { weather, snow, airQuality } = await WeatherDataService.fetchLiveData(state.ids);
            
            if (weather) {
                const processedWeather = WeatherDataService.processLiveWeatherData(weather, state.sky);
                const processedSnow = config.snowEnabled ? 
                    WeatherDataService.processSnowData(snow) : null;
                
                WeatherDOM.updateLiveWeather(processedWeather, processedSnow);
                WeatherDOM.updateLiveUnits(weather.units, state.catalogue);
                if (config.snowEnabled && snow) {
                    WeatherDOM.updateSnowUnits(snow.units, state.catalogue);
                }
                
                // Update air quality data if enabled and available
                if (config.airQualityEnabled && airQuality) {
                    WeatherDOM.updateAirQualityData(WeatherDataService.processAirQualityData(airQuality));
                }
                
                state.readingTime = weather.time || null;
                if (state.readingTime != null) {
                    showReadingAge();
                } else {
                    WeatherDOM.updateLiveIndicator('silent');
                }
            } else {
                liveFailed();
            }
        } catch (error) {
            if (config.debug) console.error('Error refreshing live data:', error);
            liveFailed();
        }
    };
    
    const AIR_QUALITY_CHARTS = ['pm25', 'pm10', 'co2', 'tvocindex', 'noxindex'];

    // Load charts for a specific range
    const loadChartsForRange = async (range) => {
        const hours = CHART_RANGES[range];

        try {
            const ids = {
                primary: state.ids.primary,
                snow: config.snowEnabled ? state.ids.snow : null,
                airQuality: config.airQualityEnabled ? state.ids.airQuality : null
            };
            const { mainData, snowData, airQualityData } = await WeatherDataService.fetchChartData(hours, ids);

            if (!mainData) {
                if (config.debug) console.log('No history returned, aborting chart load');
                return;
            }

            // Create charts for each metric
            for (const metric of Object.keys(WeatherCharts.chartTypeConfigs)) {
                if (metric === 'snowdepth' && !config.snowEnabled) continue;
                if (AIR_QUALITY_CHARTS.includes(metric) && !config.airQualityEnabled) continue;
                
                const element = WeatherDOM.getCachedElement(metric + 'Chart' + range);
                if (!element) continue;

                // Determine which data source to use
                let dataSource = mainData;
                if (metric === 'snowdepth') {
                    dataSource = snowData || mainData;
                } else if (AIR_QUALITY_CHARTS.includes(metric)) {
                    dataSource = airQualityData;
                    if (!dataSource) continue;
                }

                const chartData = WeatherCharts.processChartData(dataSource, metric);
                const options = {
                    ...WeatherCharts.getChartConfig(metric),
                    ...WeatherCharts.unitOptions(metric, dataSource, state.catalogue),
                    additionalSeries: WeatherCharts.getAdditionalSeriesData(dataSource, metric)
                };

                // Create chart with proper title
                const title = metric.charAt(0).toUpperCase() + metric.slice(1).replace(/([A-Z])/g, ' $1');
                WeatherCharts.createChart(metric, element, chartData, title, options);
            }
        } catch (error) {
            if (config.debug) console.error('Error loading charts:', error);
        }
    };

    // The band colours by temperature, so it needs the unit the forecast is in
    const setForecastUnit = (data) => {
        const code = data.units && (data.units.high_temp || data.units.temp);
        if (code) WeatherForecastBand.setTemperatureUnit(code, WeatherUtils.labelFor(state.catalogue, code));
    };
    
    // Refresh week forecast
    const refreshWeekForecast = async () => {
        try {
            const data = await WeatherDataService.fetchForecast(state.ids.primary, 'daily');
            if (!data) {
                setTimeout(refreshWeekForecast, 60000);
                return;
            }
            
            setForecastUnit(data);
            const processed = WeatherDataService.processForecastData(data, 'week', state.catalogue);
            const lastUpdated = WeatherUtils.formatLastUpdated(data.updated);
            
            WeatherDOM.updateWeekForecast(processed, lastUpdated);
            
            // Schedule next refresh
            setTimeout(refreshWeekForecast, INTERVALS.FORECAST_REFRESH);
        } catch (error) {
            if (config.debug) console.error('Error refreshing week forecast:', error);
            setTimeout(refreshWeekForecast, 60000);
        }
    };
    
    // Refresh day forecast
    const refreshDayForecast = async () => {
        try {
            const data = await WeatherDataService.fetchForecast(state.ids.primary, 'hourly');
            if (!data) {
                setTimeout(refreshDayForecast, 60000);
                return;
            }
            
            setForecastUnit(data);
            const processed = WeatherDataService.processForecastData(data, 'day', state.catalogue);
            const lastUpdated = WeatherUtils.formatLastUpdated(data.updated);
            
            WeatherDOM.updateDayForecast(processed, lastUpdated);
            
            // Schedule next refresh
            setTimeout(refreshDayForecast, INTERVALS.FORECAST_REFRESH);
        } catch (error) {
            if (config.debug) console.error('Error refreshing day forecast:', error);
            setTimeout(refreshDayForecast, 60000);
        }
    };
    
    // Setup cleanup handlers
    const setupCleanupHandlers = () => {
        // Cleanup on page unload
        window.addEventListener('beforeunload', cleanup);
        
        // Refresh when page becomes visible
        document.addEventListener('visibilitychange', () => {
            if (!document.hidden) {
                refreshLiveData();
                // Also refresh charts for current time range
                loadChartsForRange(state.currentRange);
            }
        });
    };
    
    // Cleanup function
    const cleanup = () => {
        if (state.liveDataTimer) {
            clearInterval(state.liveDataTimer);
        }
        if (state.updateTimerInterval) {
            clearInterval(state.updateTimerInterval);
        }
        if (state.chartRefreshTimer) {
            clearInterval(state.chartRefreshTimer);
        }
        if (state.alertsTimer) {
            clearInterval(state.alertsTimer);
        }
        if (state.almanacTimer) {
            clearInterval(state.almanacTimer);
        }

        WeatherCharts.destroyAllCharts();
        WeatherDOM.clearCache();
    };

    // Global function for theme refresh
    window.refreshChartsForTheme = () => {
        WeatherCharts.destroyAllCharts();
        loadChartsForRange(state.currentRange);
    };

    // Public API
    return {
        init,
        config,
        refreshLiveData,
        loadAlmanac,
        cleanup
    };
})();

// Initialize when DOM is ready
document.addEventListener('DOMContentLoaded', () => {
    WeatherApp.init();
});