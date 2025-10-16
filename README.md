# rust-weather

Simple Rust API that returns current weather in JSON using OpenWeather.

## Endpoints

- `GET /health`
- `GET /weather/city?city={name}&state={optional}&country={optional}&units=metric|imperial|standard`
- `GET /weather/state?state={name}&country={code or name}&units=...`
- `GET /weather/country?country={code or name}&units=...`
- `GET /weather/coords?lat={lat}&lon={lon}&units=...`

## Notes

- Uses OpenWeather Geocoding to resolve names, then fetches current weather by coordinates.
- Set environment variable `OPENWEATHER_API_KEY` with your OpenWeather API key.
- Server listens on `PORT` (default 3000).

## Quick start

1. Create `.env` with `OPENWEATHER_API_KEY=...` or export it in your shell.
2. Run: `cargo run`.
3. Example: `http://localhost:3000/weather/city?city=London&country=GB`.

