"""Download the reference slice: 2 km x 2 km of central Tel Aviv around
Dizengoff Square, buildings and roads, from OpenStreetMap (ODbL, credit
"© OpenStreetMap contributors"). Usage: python -I fetch_osm.py <output.json>"""
import math, sys, urllib.parse, urllib.request

LAT, LON, HALF_M = 32.0779, 34.7741, 1000.0
dlat = HALF_M / 111_320.0
dlon = HALF_M / (111_320.0 * math.cos(math.radians(LAT)))
box = f"{LAT - dlat},{LON - dlon},{LAT + dlat},{LON + dlon}"
query = f'[out:json][timeout:90];(way["building"]({box});way["highway"]({box}););out geom;'
request = urllib.request.Request(
    "https://overpass-api.de/api/interpreter",
    data=urllib.parse.urlencode({"data": query}).encode(),
    headers={"User-Agent": "engine-spike-fetch/0.1"},
)
with urllib.request.urlopen(request, timeout=180) as response:
    body = response.read()
with open(sys.argv[1], "wb") as out:
    out.write(body)
print(len(body), "bytes")
