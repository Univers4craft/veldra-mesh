/**
 * Desktop weather (Open-Meteo, no key): current weather and 7 days for the
 * chosen city, kept on this PC. Updated every 30 minutes.
 */
import { api } from '../api.js';
import { locale, t } from '../i18n.js';
import { el, errorMessage, prefs } from '../ui.js';

const CITY_KEY = 'home.weather.city';
const EVERY = 30 * 60 * 1000;

/** WMO weather codes grouped: [text key, symbol]. */
function sky(code, day = true) {
    if (code === 0) return ['clear', day ? '☀️' : '🌙'];
    if (code <= 2) return ['partly', day ? '⛅' : '☁️'];
    if (code === 3) return ['cloudy', '☁️'];
    if (code <= 48) return ['fog', '🌫️'];
    if (code <= 57) return ['drizzle', '🌦️'];
    if (code <= 67 || (code >= 80 && code <= 82)) return ['rain', '🌧️'];
    if (code <= 77 || code === 85 || code === 86) return ['snow', '🌨️'];
    return ['storm', '⛈️'];
}

export function buildWeather(body) {
    const input = el('input', { class: 'input', type: 'search', placeholder: t('weather.city'), 'aria-label': t('weather.city'), value: prefs.get(CITY_KEY) ?? '' });
    const form = el('form', { class: 'widget__row' }, input, el('button', { class: 'btn btn--primary btn--sm', type: 'submit', text: t('weather.show') }));
    const out = el('div', { class: 'weather' });
    body.append(form, out);

    async function load() {
        const city = input.value.trim();
        if (!city) {
            out.replaceChildren(el('p', { class: 'widget__hint', text: t('weather.hint') }));
            return;
        }
        out.replaceChildren(el('p', { class: 'widget__hint', text: t('weather.loading') }));
        try {
            render(await api.weather(city, locale()));
            prefs.set(CITY_KEY, city);
        } catch (err) {
            out.replaceChildren(el('p', { class: 'widget__hint', text: errorMessage(err) }));
        }
    }

    function render({ place, current, daily }) {
        const [key, symbol] = sky(current.weather_code, current.is_day !== 0);
        const days = (daily.time ?? []).map((date, i) => {
            const [dayKey, daySymbol] = sky(daily.weather_code[i]);
            return el('li', { class: 'weather__day', title: t(`weather.sky.${dayKey}`) },
                el('span', { class: 'weather__name', text: new Date(`${date}T12:00:00`).toLocaleDateString(locale(), { weekday: 'short' }) }),
                el('span', { class: 'weather__symbol', text: daySymbol, 'aria-label': t(`weather.sky.${dayKey}`) }),
                el('span', { class: 'weather__range', text: `${Math.round(daily.temperature_2m_max[i])}° / ${Math.round(daily.temperature_2m_min[i])}°` }),
                el('span', { class: 'widget__meta', text: `💧 ${daily.precipitation_probability_max?.[i] ?? 0} %` }));
        });
        out.replaceChildren(
            el('div', { class: 'weather__now' },
                el('span', { class: 'weather__big-symbol', text: symbol, 'aria-hidden': 'true' }),
                el('div', {},
                    el('strong', { class: 'weather__temp', text: `${Math.round(current.temperature_2m)}°C` }),
                    el('div', { text: t(`weather.sky.${key}`) }),
                    el('div', { class: 'widget__meta', text: [place.name, place.region, place.country].filter(Boolean).join(', ') }))),
            el('div', { class: 'widget__meta', text: t('weather.details', {
                feels: Math.round(current.apparent_temperature), humidity: current.relative_humidity_2m, wind: Math.round(current.wind_speed_10m),
            }) }),
            el('ul', { class: 'weather__week' }, ...days));
    }

    form.addEventListener('submit', (e) => {
        e.preventDefault();
        load();
    });
    const loop = setInterval(() => (body.isConnected ? load() : clearInterval(loop)), EVERY);
    load();
    return null;
}
