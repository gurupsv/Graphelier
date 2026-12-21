def get_weather(place: str, start_date: str, end_date: str) -> str:
    """Daily weather for a place between two dates (YYYY-MM-DD, inclusive).
    Past dates come from historical data, recent and near-future dates from the forecast."""
    import json
    import os
    import urllib.error
    import urllib.parse
    import urllib.request
    from datetime import date, timedelta

    timeout = float(os.environ.get("WEATHER_TIMEOUT", "15"))

    def fetch(url, params):
        full = url + "?" + urllib.parse.urlencode(params)
        try:
            with urllib.request.urlopen(full, timeout=timeout) as r:
                return json.load(r)
        except urllib.error.HTTPError as e:
            try:
                reason = json.load(e).get("reason", "")
            except Exception:
                reason = ""
            raise RuntimeError(f"weather service said {e.code}: {reason}")

    try:
        start, end = date.fromisoformat(start_date), date.fromisoformat(end_date)
    except ValueError:
        return "error: dates must look like 2026-07-04"
    if end < start:
        return "error: end_date is before start_date"
    if (end - start).days > 92:
        return "error: ask for at most 93 days at a time"

    try:
        # 1. place name -> coordinates
        geo = fetch("https://geocoding-api.open-meteo.com/v1/search",
                    {"name": place, "count": 1, "language": "en", "format": "json"})
        if not geo.get("results"):
            return f"error: no place found for '{place}'"
        g = geo["results"][0]
        where = ", ".join(x for x in (g["name"], g.get("admin1"), g.get("country")) if x)

        # 2. historical archive lags a few days; use the forecast API for recent/future dates
        old = end <= date.today() - timedelta(days=7)
        url = ("https://archive-api.open-meteo.com/v1/archive" if old
               else "https://api.open-meteo.com/v1/forecast")
        data = fetch(url, {
            "latitude": g["latitude"], "longitude": g["longitude"],
            "start_date": start.isoformat(), "end_date": end.isoformat(),
            "daily": "weather_code,temperature_2m_max,temperature_2m_min,"
                     "precipitation_sum,wind_speed_10m_max",
            "timezone": "auto",
        })
    except Exception as e:
        return f"error: {e}"

    codes = {0: "clear", 1: "mostly clear", 2: "partly cloudy", 3: "overcast",
             45: "fog", 48: "fog", 51: "light drizzle", 53: "drizzle", 55: "heavy drizzle",
             61: "light rain", 63: "rain", 65: "heavy rain", 71: "light snow", 73: "snow",
             75: "heavy snow", 80: "rain showers", 81: "rain showers", 82: "violent showers",
             95: "thunderstorm", 96: "thunderstorm, hail", 99: "thunderstorm, hail"}

    d = data["daily"]
    rows, hi, lo, rain = [], [], [], 0.0
    for i, day in enumerate(d["time"]):
        tmax, tmin = d["temperature_2m_max"][i], d["temperature_2m_min"][i]
        p, w = d["precipitation_sum"][i], d["wind_speed_10m_max"][i]
        if tmax is None:  # no data yet for that day
            rows.append(f"{day}: no data")
            continue
        hi.append(tmax); lo.append(tmin); rain += p or 0
        rows.append(f"{day}: {codes.get(d['weather_code'][i], 'n/a')}, "
                    f"{tmin:.0f}-{tmax:.0f} °C, rain {p or 0:.1f} mm, wind up to {w:.0f} km/h")

    summary = ""
    if hi:
        summary = (f"\nSummary: avg high {sum(hi)/len(hi):.1f} °C, avg low {sum(lo)/len(lo):.1f} °C, "
                   f"total rain {rain:.1f} mm over {len(hi)} days")
    return f"Weather for {where} ({start} to {end})\n" + "\n".join(rows) + summary
