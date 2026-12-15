// Weather Dashboard Chart Module
// This module handles all chart-related functionality

const WeatherCharts = (function() {
    'use strict';
    
    // Chart registry to track created charts
    const chartRegistry = new Map();
    
    // Helper function to get air quality chart color based on latest value
    const getAirQualityChartColor = (chartType, data) => {
        // Get the most recent value to determine the color
        if (!data || data.length === 0) return WeatherUtils.getCSSVariable('--chart-series-color');
        
        const latestValue = data[data.length - 1][1];
        return WeatherUtils.getAirQualityMetricColor(chartType, latestValue);
    };
    
    // Helper function to create color zones for air quality charts using centralized thresholds
    const getAirQualityZones = (chartType) => {
        const thresholds = WeatherUtils.getAirQualityThresholds(chartType);
        if (!thresholds || thresholds.length === 0) return null;
        
        const zones = [];
        
        // Convert thresholds to Highcharts zones format
        // Each zone defines the color up to the threshold value
        for (const threshold of thresholds) {
            const color = WeatherUtils.getAirQualityColor(threshold.level);
            
            if (threshold.max === Infinity) {
                // Last zone - no value limit
                zones.push({ color: color });
            } else {
                // Zone with upper limit
                zones.push({ 
                    value: threshold.max, 
                    color: color 
                });
            }
        }
        
        return zones;
    };
    
    // Default chart options factory
    const getDefaultChartOptions = () => ({
        chart: {
            backgroundColor: WeatherUtils.getCSSVariable('--chart-bg'),
            style: { 
                fontFamily: 'Inconsolata, Roboto, sans-serif',
                color: WeatherUtils.getCSSVariable('--chart-text')
            }
        },
        credits: { enabled: false },
        time: { useUTC: false },
        xAxis: {
            type: 'datetime',
            dateTimeLabelFormats: { hour: '%l %p', minute: '%I:%M %p' },
            lineColor: WeatherUtils.getCSSVariable('--chart-grid'),
            tickColor: WeatherUtils.getCSSVariable('--chart-grid'),
            labels: { style: { color: WeatherUtils.getCSSVariable('--chart-text') } }
        },
        tooltip: {
            backgroundColor: WeatherUtils.getCSSVariable('--chart-tooltip-bg'),
            borderColor: WeatherUtils.getCSSVariable('--chart-tooltip-border'),
            style: { color: WeatherUtils.getCSSVariable('--chart-text') }
        }
    });
    
    // Chart type configurations
    const chartTypeConfigs = {
        temperature: {
            yAxisLabel: "Degrees F",
            chartType: "spline",
            tooltipDecimals: 1,
            unit: "°F"
        },
        humidity: {
            yAxisLabel: "Percent",
            chartType: "spline",
            tooltipDecimals: 1,
            unit: "%"
        },
        snowdepth: {
            displayName: "Measured Depth (Raw)",
            yAxisLabel: "inches",
            chartType: "spline",
            tooltipDecimals: 2,
            unit: " in"
        },
        barometer: {
            yAxisLabel: "inches Hg",
            chartType: "spline",
            tooltipDecimals: 2,
            unit: " inHg"
        },
        windspeed: {
            yAxisLabel: "MPH",
            chartType: "spline",
            tooltipDecimals: 1,
            unit: " MPH"
        },
        winddirection: {
            yAxisLabel: "",
            chartType: "vector",
            tooltipFormat: {
                pointFormat: '<span style="color:{point.color}">●</span> {point.x:%e %b, %l:%M %p}<br/>Speed: <b>{point.length:.1f} MPH</b><br/>Direction: <b>{point.direction:.0f}°</b>'
            }
        },
        rainfall: {
            yAxisLabel: "Inches",
            chartType: "column",
            tooltipDecimals: 2,
            unit: " in"
        },
        solarwatts: {
            yAxisLabel: "Watts/m²",
            chartType: "spline",
            tooltipDecimals: 1,
            unit: " W/m²",
            additionalSeries: [{
                name: "Maximum Potential Solar Radiation",
                data: [],
                color: 'rgb(255, 81, 0)'
            }]
        },
        voltage: {
            yAxisLabel: "Volts",
            chartType: "spline",
            tooltipDecimals: 2,
            unit: " V"
        },
        pm25: {
            displayName: "PM2.5",
            yAxisLabel: "µg/m³",
            chartType: "spline",
            tooltipDecimals: 1,
            unit: " µg/m³",
            plotLines: [
                { value: 12, color: '#2aa22a', width: 1, dashStyle: 'dash', label: { text: 'Good', style: { color: '#2aa22a' } } },
                { value: 35, color: '#ffbf00', width: 1, dashStyle: 'dash', label: { text: 'Moderate', style: { color: '#ffbf00' } } },
                { value: 55, color: '#ff7e00', width: 1, dashStyle: 'dash', label: { text: 'Unhealthy', style: { color: '#ff7e00' } } }
            ]
        },
        pm10: {
            displayName: "PM10",
            yAxisLabel: "µg/m³",
            chartType: "spline",
            tooltipDecimals: 1,
            unit: " µg/m³",
            plotLines: [
                { value: 54, color: '#2aa22a', width: 1, dashStyle: 'dash', label: { text: 'Good', style: { color: '#2aa22a' } } },
                { value: 154, color: '#ffbf00', width: 1, dashStyle: 'dash', label: { text: 'Moderate', style: { color: '#ffbf00' } } }
            ]
        },
        co2: {
            displayName: "CO₂",
            yAxisLabel: "ppm",
            chartType: "spline",
            tooltipDecimals: 0,
            unit: " ppm",
            plotLines: [
                { value: 800, color: '#2aa22a', width: 1, dashStyle: 'dash', label: { text: 'Good', style: { color: '#2aa22a' } } },
                { value: 1000, color: '#ffbf00', width: 1, dashStyle: 'dash', label: { text: 'Fair', style: { color: '#ffbf00' } } },
                { value: 1500, color: '#ff7e00', width: 1, dashStyle: 'dash', label: { text: 'Poor', style: { color: '#ff7e00' } } }
            ]
        },
        tvocindex: {
            displayName: "TVOC Index",
            yAxisLabel: "Index",
            chartType: "spline",
            tooltipDecimals: 0,
            unit: "",
            plotLines: [
                { value: 100, color: '#2aa22a', width: 1, dashStyle: 'dash', label: { text: 'Excellent', style: { color: '#2aa22a' } } },
                { value: 200, color: '#ffbf00', width: 1, dashStyle: 'dash', label: { text: 'Good', style: { color: '#ffbf00' } } },
                { value: 300, color: '#ff7e00', width: 1, dashStyle: 'dash', label: { text: 'Fair', style: { color: '#ff7e00' } } },
                { value: 400, color: '#ff0000', width: 1, dashStyle: 'dash', label: { text: 'Poor', style: { color: '#ff0000' } } }
            ]
        },
        noxindex: {
            displayName: "NOx Index",
            yAxisLabel: "Index",
            chartType: "spline",
            tooltipDecimals: 0,
            unit: "",
            plotLines: [
                { value: 100, color: '#2aa22a', width: 1, dashStyle: 'dash', label: { text: 'Excellent', style: { color: '#2aa22a' } } },
                { value: 200, color: '#ffbf00', width: 1, dashStyle: 'dash', label: { text: 'Good', style: { color: '#ffbf00' } } },
                { value: 300, color: '#ff7e00', width: 1, dashStyle: 'dash', label: { text: 'Fair', style: { color: '#ff7e00' } } },
                { value: 400, color: '#ff0000', width: 1, dashStyle: 'dash', label: { text: 'Poor', style: { color: '#ff0000' } } }
            ]
        }
    };
    
    // Create a single chart
    const createChart = (chartName, targetDiv, data, title, customOptions = {}) => {
        const config = chartTypeConfigs[chartName] || {};
        const { displayName, yAxisLabel, chartType = 'spline', tooltipFormat, additionalSeries = [], unit = '', tooltipDecimals } = { ...config, ...customOptions };
        
        // Use display name if available, otherwise use title
        const seriesName = displayName || title;
        
        const baseOptions = getDefaultChartOptions();
        
        const chartConfig = {
            ...baseOptions,
            chart: {
                ...baseOptions.chart,
                type: chartType,
                renderTo: targetDiv
            },
            title: {
                text: null  // Remove duplicate title
            },
            // A history has a slot for every step; a station reporting less often than
            // the step leaves empty ones, which the line passes over as /span's did.
            plotOptions: { series: { connectNulls: true } },
            xAxis: {
                ...baseOptions.xAxis,
                plotBands: customOptions.xAxisPlotBands || []  // Support custom plotBands
            },
            yAxis: chartType === 'vector' ? { visible: false } : {
                title: {
                    text: yAxisLabel,
                    style: { color: WeatherUtils.getCSSVariable('--chart-text') }
                },
                gridLineColor: WeatherUtils.getCSSVariable('--chart-grid'),
                labels: { style: { color: WeatherUtils.getCSSVariable('--chart-text') } }
            },
            legend: { 
                enabled: additionalSeries.length > 0,
                align: 'center',
                verticalAlign: 'bottom',
                layout: 'horizontal',
                itemStyle: { 
                    color: WeatherUtils.getCSSVariable('--chart-text'),
                    fontSize: '12px'
                },
                itemHoverStyle: {
                    color: WeatherUtils.getCSSVariable('--chart-series-color')
                },
                backgroundColor: 'transparent',
                borderWidth: 0,
                y: 10
            },
            tooltip: (() => {
                // Air quality charts get a custom formatter
                if (['pm25', 'pm10', 'co2', 'tvocindex', 'noxindex'].includes(chartName)) {
                    return {
                        ...baseOptions.tooltip,
                        formatter: function() {
                            const value = this.y;
                            const level = WeatherUtils.getAirQualityLevel(chartName, value);
                            const status = WeatherUtils.getAirQualityStatusText(level);
                            const color = WeatherUtils.getAirQualityColor(level);
                            const decimals = tooltipDecimals || 2;
                            
                            return `<b>${Highcharts.dateFormat('%A, %b %e, %l:%M %p', this.x)}</b><br/>` +
                                   `<span style="color:${this.color}">\u25CF</span> ${seriesName}: <b>${value.toFixed(decimals)}${unit}</b><br/>` +
                                   `<span style="color:${color}">\u25CF</span> Status: <b style="color:${color}">${status}</b>`;
                        }
                    };
                } else {
                    // Standard charts use tooltipFormat if provided, otherwise valueDecimals/valueSuffix
                    return {
                        ...baseOptions.tooltip,
                        ...(tooltipFormat || {
                            valueDecimals: tooltipDecimals || 2,
                            valueSuffix: unit
                        })
                    };
                }
            })(),
            series: [
                {
                    name: seriesName,
                    data: data,
                    color: ['pm25', 'pm10', 'co2', 'tvocindex', 'noxindex'].includes(chartName) 
                        ? getAirQualityChartColor(chartName, data)
                        : WeatherUtils.getCSSVariable('--chart-series-color'),
                    zones: ['pm25', 'pm10', 'co2', 'tvocindex', 'noxindex'].includes(chartName)
                        ? getAirQualityZones(chartName)
                        : undefined,
                    zoneAxis: 'y',
                    marker: {
                        enabled: false,
                        states: {
                            hover: {
                                enabled: true,
                                radius: 3
                            }
                        }
                    }
                },
                ...additionalSeries.map(series => ({
                    ...series,
                    color: series.color || WeatherUtils.getCSSVariable('--chart-series-color-alt'),
                    dashStyle: series.dashStyle || 'Solid',
                    marker: {
                        enabled: false,
                        states: {
                            hover: {
                                enabled: true,
                                radius: 3
                            }
                        }
                    }
                }))
            ]
        };
        
        const chart = new Highcharts.Chart(chartConfig);
        
        // Register the chart
        const chartKey = `${chartName}_${targetDiv}`;
        if (chartRegistry.has(chartKey)) {
            chartRegistry.get(chartKey).destroy();
        }
        chartRegistry.set(chartKey, chart);
        
        return chart;
    };
    
    // The metric and aggregate each chart draws from a v2 history.
    const SERIES = {
        temperature: ['out_temp', 'mean'],
        humidity: ['out_humidity', 'mean'],
        barometer: ['barometer', 'mean'],
        windspeed: ['wind_speed', 'mean'],
        winddirection: ['wind_speed', 'mean'],
        rainfall: ['rain_incremental', 'total'],
        solarwatts: ['solar_watts', 'mean'],
        voltage: ['station_battery_voltage', 'mean'],
        snowdepth: ['snow_depth', 'mean'],
        pm25: ['pm25', 'mean'],
        pm10: ['extra_float2', 'mean'],      // PM10 stored in extra_float2
        co2: ['co2', 'mean'],
        tvocindex: ['extra_float3', 'mean'], // TVOC Index stored in extra_float3
        noxindex: ['extra_float4', 'mean']   // NOx Index stored in extra_float4
    };

    const pairs = (history, metric, aggregate) =>
        WeatherUtils.columnsToPoints(history, metric, aggregate).map(p => [p.x.getTime(), p.y]);

    // A v2 history as one chart's points.
    const processChartData = (history, chartType, options = {}) => {
        if (chartType === 'winddirection') {
            const speed = WeatherUtils.columnsToPoints(history, 'wind_speed', 'mean');
            const dir = WeatherUtils.columnsToPoints(history, 'wind_dir', 'circular_mean');
            const dataModulo = options.modulo || WeatherUtils.calculateDataModulo(dir.length);
            return dir
                .map((p, i) => [p.x.getTime(), 0, speed[i] ? speed[i].y : null, p.y])
                .filter((point, i) => point[3] != null && (i % dataModulo === 0 || dir.length < 50));
        }
        const series = SERIES[chartType];
        return series ? pairs(history, series[0], series[1]) : [];
    };

    // Get additional series data (for charts like solar that have multiple series)
    const getAdditionalSeriesData = (history, chartType) => {
        if (chartType === 'temperature' && history) {
            return [{
                name: "Feels Like",
                data: pairs(history, 'feels_like', 'mean'),
                color: 'rgb(255, 127, 80)',  // Coral color
                dashStyle: 'ShortDash'
            }, {
                name: "Dewpoint",
                data: pairs(history, 'dew_point', 'mean'),
                color: 'rgb(135, 206, 250)',  // Light sky blue
                dashStyle: 'ShortDot'
            }];
        }

        if (chartType === 'snowdepth' && history) {
            const estimated = pairs(history, 'snow_depth_corrected', 'mean').filter(p => p[1] > 0);
            if (!estimated.length) return [];
            return [{
                name: "Estimated Depth (Dips Removed)",
                data: estimated,
                color: 'rgb(255, 127, 80)',  // Coral/orange, to stand apart from the measured depth
                dashStyle: 'Dot',
                lineWidth: 2
            }];
        }

        if (chartType === 'solarwatts' && history) {
            return [{
                name: "Maximum Potential Solar Radiation",
                data: pairs(history, 'potential_solar_watts', 'mean')
            }];
        }

        return [];
    };

    const windPointFormat = (label) =>
        '<span style="color:{point.color}">●</span> {point.x:%e %b, %l:%M %p}<br/>Speed: <b>{point.length:.1f} ' +
        label + '</b><br/>Direction: <b>{point.direction:.0f}°</b>';

    // Axis and tooltip units for the charts whose unit follows the website's setting.
    const CONVERTED = ['temperature', 'barometer', 'windspeed', 'winddirection', 'rainfall', 'snowdepth'];
    const unitOptions = (chartType, history, catalogue) => {
        if (!CONVERTED.includes(chartType)) return {};
        const code = history && history.units && history.units[SERIES[chartType][0]];
        if (!code) return {};
        const label = WeatherUtils.labelFor(catalogue, code);
        if (chartType === 'winddirection') return { tooltipFormat: { pointFormat: windPointFormat(label) } };
        return { yAxisLabel: label, unit: chartType === 'temperature' ? label : ' ' + label };
    };
    
    // Destroy all charts
    const destroyAllCharts = () => {
        chartRegistry.forEach(chart => {
            if (chart && chart.destroy) {
                chart.destroy();
            }
        });
        chartRegistry.clear();
    };
    
    // Destroy specific chart
    const destroyChart = (chartKey) => {
        if (chartRegistry.has(chartKey)) {
            const chart = chartRegistry.get(chartKey);
            if (chart && chart.destroy) {
                chart.destroy();
            }
            chartRegistry.delete(chartKey);
        }
    };
    
    // Get chart configuration
    const getChartConfig = (chartName) => {
        return chartTypeConfigs[chartName] || null;
    };

    // Public API
    return {
        createChart,
        processChartData,
        getAdditionalSeriesData,
        unitOptions,
        destroyAllCharts,
        destroyChart,
        getChartConfig,
        chartTypeConfigs
    };
})();

// Make available globally if needed
if (typeof module !== 'undefined' && module.exports) {
    module.exports = WeatherCharts;
}