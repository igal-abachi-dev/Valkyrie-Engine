--!strict
-- 10,000 guards: patrol, chase the player when close, remember alerts.
local SPEED = 3.0
local total = 0 -- script-local state, carried across reloads by save/load

local function step(x: number, z: number, alert: number, px: number, pz: number): (number, number, number, number, number)
	local dx, dz = px - x, pz - z
	local d2 = dx * dx + dz * dz
	local vx, vz = 0, 0
	if d2 < 100 and d2 > 0.01 then
		local s = SPEED / math.sqrt(d2)
		vx, vz = dx * s, dz * s
		if alert == 0 then
			total += 1
		end
		alert = 1
	else
		vx, vz = -z * 0.1, x * 0.1
		alert = 0
	end
	return x + vx / 60, z + vz / 60, vx, vz, alert
end

-- Batched: the host copies component columns into a buffer once per tick.
function tick(b: buffer, n: number, px: number, pz: number)
	for i = 0, n - 1 do
		local o = i * 20
		local x, z, vx, vz, alert = step(buffer.readf32(b, o), buffer.readf32(b, o + 4), buffer.readf32(b, o + 16), px, pz)
		buffer.writef32(b, o, x)
		buffer.writef32(b, o + 4, z)
		buffer.writef32(b, o + 8, vx)
		buffer.writef32(b, o + 12, vz)
		buffer.writef32(b, o + 16, alert)
	end
end

-- Chatty: one host call per field, the obvious way to write gameplay code.
function tick_calls(n: number, px: number, pz: number)
	for i = 0, n - 1 do
		local x, z, vx, vz, alert = step(get(i, 0), get(i, 1), get(i, 4), px, pz)
		set(i, 0, x)
		set(i, 1, z)
		set(i, 2, vx)
		set(i, 3, vz)
		set(i, 4, alert)
	end
end

function save(): number
	return total
end

function load(v: number)
	total = v
end
