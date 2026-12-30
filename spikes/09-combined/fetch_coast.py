"""Download the sea edge of the reference slice from OpenStreetMap: coastline,
beaches, the marina, piers, breakwaters and parks (ODbL, credit
"(c) OpenStreetMap contributors"). Usage: python -I fetch_coast.py <output.json>"""
import math, sys, urllib.parse, urllib.request

LAT, LON = 32.0779, 34.7741
MX = 111_320.0 * math.cos(math.radians(LAT))
# The slice plus some margin, so the coast runs past both ends.
box = f"{LAT - 1500 / 111_320.0},{LON - 1900 / MX},{LAT + 1500 / 111_320.0},{LON + 1100 / MX}"
wanted = ('"natural"="coastline"', '"natural"="beach"', '"natural"="water"', '"leisure"="marina"',
          '"leisure"="park"', '"man_made"="pier"', '"man_made"="breakwater"', '"man_made"="groyne"')
query = "[out:json][timeout:90];(" + "".join(f"way[{w}]({box});" for w in wanted) + ");out geom;"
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
