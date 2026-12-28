-- walls taller than the roof, drawn with the released 2.1.3: a gable house, a hip house, low walls
local function ring(x, h)
  local p = {{x, 0}, {x + 10, 0}, {x + 10, 8}, {x, 8}}
  local out = {}
  for i = 1, 4 do
    local a, b = p[i], p[i % 4 + 1]
    out[i] = wall{a = vec3(a[1], a[2], 0), b = vec3(b[1], b[2], 0), height = h}
  end
  return out
end
local function outline(x) return {vec3(x, 0, 0), vec3(x + 10, 0, 0), vec3(x + 10, 8, 0), vec3(x, 8, 0)} end
for _, house in ipairs{{0, {2, 4}}, {20, {}}} do
  local x, gables = house[1], house[2]
  local w = ring(x, 6)
  wall{a = vec3(x + 5, 0, 0), b = vec3(x + 5, 8, 0), height = 6}
  window{wall = w[1], at = 3, width = 1.2, height = 1.4, sill = 0.9}
  window{wall = w[2], at = 4, width = 1.2, height = 1.6, sill = 2.6}
  door{wall = w[3], at = 3}
  roof{outline = outline(x), slope = "35 deg", offset = 3, overhang = 0.4, gables = gables}
end
ring(40, 2.5)
roof{outline = outline(40), slope = "35 deg", offset = 3, gables = {2, 4}}
