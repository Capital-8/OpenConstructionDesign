-- SPDX-License-Identifier: AGPL-3.0-only
-- Eiffel Tower as a lattice steel model, with one riveted joint of the shaft modelled in full. Geometry demonstration only.
--   ddc run --new tower.lua --out tower.ddc --param pass=1        (legs, piers, arches)
--   ddc run tower.ddc tower.lua --out tower.ddc --force --param pass=2   (platforms, shaft, top)
--   ddc run --new tower.lua --out joint.ddc --param pass=3        (the joint alone, same place and parts)
--   ddc run --new tower.lua --out flat.ddc --param pass=4         (the joint laid flat for its drawing)
local pass = param("pass", 0, {min = 0, max = 4})
local pi, sin, cos, sqrt, abs, max, min, floor = math.pi, math.sin, math.cos, math.sqrt, math.abs, math.max, math.min, math.floor
local V = vec3
local X, Y, Z = V(1, 0, 0), V(0, 1, 0), V(0, 0, 1)
local IRON = "Paint Eiffel brown #6d4b36"
local DARK = "Paint Eiffel dark #593c2b"
local RIVET = "Paint Eiffel rivet #7a563f"
local STONE = "Paint limestone #cfc4ae"
local PAVE = "Paint gravel #c9bb9c"
local function unit(v) return v * (1 / v:length()) end

-- ------------------------------------------------------------------ helpers
local record
local function emit(name, form, mat)
  if record then record[#record + 1] = {name = name, form = form, material = mat} else part(name, form, mat) end
end
local function collect(fn) local r = record; record = {}; fn(); local l = record; record = r; return l end
local function around(name, fn) -- four times about the tower axis
  local c = define_component(name, collect(fn))
  for k = 0, 3 do place(c, V(0, 0, 0), k * pi / 2) end
end
local function frame(z)
  local x = Z:cross(z)
  if x:length() < 1e-9 then x = X else x = unit(x) end
  return x, z:cross(x)
end
-- a profile pushed from a to b, its u axis towards ex
local function push(name, prof, a, b, ex, mat)
  local x, y = frame(unit(b - a))
  emit(name, extrude(prof, a, b, math.atan(ex:dot(y), ex:dot(x))), mat or IRON)
end
local cache = {}
local function poly(key, fn) local p = cache[key]; if not p then p = profile.polygon(fn()); cache[key] = p end; return p end
local function rect(w, h) return poly("r" .. w .. "x" .. h, function() return {{-w / 2, -h / 2}, {w / 2, -h / 2}, {w / 2, h / 2}, {-w / 2, h / 2}} end) end
-- angle in the corner su, sv of a w x h box
local function angle(w, h, l, t, su, sv)
  return poly(table.concat({"L", w, h, l, t, su, sv}, " "), function()
    local p = {{w / 2, h / 2}, {w / 2 - l, h / 2}, {w / 2 - l, h / 2 - t}, {w / 2 - t, h / 2 - t}, {w / 2 - t, h / 2 - l}, {w / 2, h / 2 - l}}
    local q = {}
    for i = 1, 6 do local k = su * sv > 0 and i or 7 - i; q[i] = {p[k][1] * su, p[k][2] * sv} end
    return q
  end)
end
-- one flat bar folded to and fro between two edges: the lacing of a whole face in one part
local function lacing(len, half, wd, pitch)
  local n = max(2, floor(len / pitch + 0.5))
  local s = len / n
  return poly(table.concat({"z", n, floor(s * 1000), half}, " "), function()
    local dv = wd / 2 * sqrt(s * s + 4 * half * half) / s -- half the width of the bar, measured across the face
    local amp = max(half - dv, 0.01)
    local up = {}
    for i = 0, n do up[#up + 1] = {-len / 2 + i * s, (i % 2 == 0 and -amp or amp) - dv} end
    for i = n, 0, -1 do up[#up + 1] = {-len / 2 + i * s, (i % 2 == 0 and -amp or amp) + dv} end
    return up
  end)
end
-- lattice girder a-b: four angles and lacing on the faces; n = the normal of the face it lies in
local function girder(name, a, b, n, w, h, l, lw, pitch, faces)
  local d = unit(b - a)
  local s = unit(n:cross(d))
  for _, su in ipairs{-1, 1} do
    for _, sv in ipairs{-1, 1} do push(name .. " angle", angle(w, h, l, 0.02, su, sv), a, b, s, IRON) end
  end
  local len, m = (b - a):length() - 0.1, (a + b) * 0.5
  local t = 0.014
  local function face(nn, off, half)
    push(name .. " lacing", lacing(len, half - 0.03, lw, pitch), m + nn * off, m + nn * (off + t), d, DARK)
  end
  face(n, h / 2, w / 2); face(n * -1, h / 2, w / 2)
  if faces == 4 then face(s, w / 2, h / 2); face(s * -1, w / 2, h / 2) end
end
-- flat plate through points of a plane, thickness t centred
local function plate(name, pts, n, t, mat)
  local x, y = frame(n)
  local o, p = pts[1], {}
  for i = 1, #pts do local d = pts[i] - o; p[i] = {d:dot(x), d:dot(y)} end
  emit(name, extrude(profile.polygon(p), o - n * (t / 2), o + n * (t / 2)), mat or IRON)
end

-- ------------------------------------------------------------------ outline of the tower
local Z1, Z2, ZM, Z3 = 57.6, 115.7, 190, 276.1
local ZB = 4.0 -- top of the masonry
local function outer(z)
  if z <= Z1 then return 60.6 + (35.0 - 60.6) * z / Z1 end
  if z <= Z2 then return 35.0 + (19.6 - 35.0) * (z - Z1) / (Z2 - Z1) end
  return 5.0 + 14.6 * ((Z3 - z) / (Z3 - Z2)) ^ 2
end
local function inner(z)
  if z <= Z1 then return 37.6 + (19.6 - 37.6) * z / Z1 end
  if z <= Z2 then return 19.6 + (9.2 - 19.6) * (z - Z1) / (Z2 - Z1) end
  return z >= ZM and 0 or 9.2 * ((ZM - z) / (ZM - Z2)) ^ 1.15
end
-- the four chords of the south-west leg; faces as pairs of chords with the normal outwards
local function corner(k, z)
  local o, i = outer(z), inner(z)
  if k == 1 then return V(-o, -o, z) elseif k == 2 then return V(-i, -o, z) elseif k == 3 then return V(-o, -i, z) end
  return V(-i, -i, z)
end
local FACES = {{1, 2}, {3, 1}, {4, 3}, {2, 4}}
local function normal(f, z0, z1)
  local a, b, c = corner(f[1], z0), corner(f[2], z0), corner(f[1], z1)
  return unit((b - a):cross(c - a))
end

-- ------------------------------------------------------------------ legs below the second platform
local function leg(levels, size, l)
  local box = poly("box" .. size, function() -- box chord, its cover plates standing out
    local s, p, t = size / 2, size / 2 + 0.07, 0.035
    return {{-p, -s - t}, {p, -s - t}, {p, -s}, {s, -s}, {s, s}, {p, s}, {p, s + t}, {-p, s + t}, {-p, s}, {-s, s}, {-s, -s}, {-p, -s}}
  end)
  local n = #levels - 1
  for k = 1, 4 do
    push("leg chord", box, corner(k, levels[1]), corner(k, levels[#levels]), k == 3 and Y or X, IRON)
  end
  for i = 1, n do
    local z0, z1 = levels[i], levels[i + 1]
    for j, f in ipairs(FACES) do
      local nn = normal(f, levels[1], levels[#levels])
      local a0, b0, a1, b1 = corner(f[1], z0), corner(f[2], z0), corner(f[1], z1), corner(f[2], z1)
      local function between(p, q, w, name, off)
        local d = unit(q - p)
        girder(name, p + d * off, q - d * off, nn, w, w * 0.8, l, w * 0.13, w * 0.95, j <= 2 and 4 or 2)
      end
      between(a1, b1, size * 0.85, "leg strut", size * 0.55)
      local c = (a0 + b1) * 0.5
      local e = (a1 + b0) * 0.5
      between(a0, b1, size * 0.8, "leg diagonal", size * 1.5)
      -- the second diagonal in two halves, joined at the crossing
      local t = 0.5
      local m = (c + e) * t
      local d = unit(b0 - a1)
      local r = size * 0.55
      girder("leg diagonal", a1 + d * size * 1.5, m - d * r, nn, size * 0.8, size * 0.64, l, size * 0.104, size * 0.76, 2)
      girder("leg diagonal", m + d * r, b0 - d * size * 1.5, nn, size * 0.8, size * 0.64, l, size * 0.104, size * 0.76, 2)
      if j <= 2 then -- gusset plates outside: the crossing and the chord joints
        local g = size * 1.15
        local h, v = unit(b0 - a0), unit((a1 + b1) - (a0 + b0))
        local o = nn * (size * 0.32 + 0.035)
        plate("leg gusset", {m + o - h * g, m + o - v * g * 0.7, m + o + h * g, m + o + v * g * 0.7}, nn, 0.03, IRON)
        for s, p in pairs{[1] = a1, [-1] = b1} do
          local q = p + o + nn * (size * 0.2)
          local e1 = h * s
          plate("leg gusset", {q - v * 2.0 * size, q + e1 * 1.0 * size - v * 2.0 * size, q + e1 * 2.3 * size - v * 0.7 * size,
            q + e1 * 2.3 * size + v * 0.7 * size, q + e1 * 1.0 * size + v * 2.0 * size, q + v * 2.0 * size}, nn, 0.03, IRON)
        end
      end
    end
  end
end

local function frustum(name, c, w0, w1, z0, z1, mat) -- battered block by steps of ashlar
  local n = 5
  for i = 0, n - 1 do
    local w = w0 + (w1 - w0) * i / (n - 1)
    local a = z0 + (z1 - z0) * i / n
    push(name, rect(floor(w * 100) / 100, floor(w * 100) / 100), V(c.x, c.y, a), V(c.x, c.y, a + (z1 - z0) / n - 0.025), X, mat)
  end
end
local function piers()
  for k = 1, 4 do
    local c = corner(k, ZB)
    frustum("masonry pier", c, 6.4, 4.4, 0.25, ZB - 0.35, STONE)
    push("bearing shoe", rect(2.2, 2.2), V(c.x, c.y, ZB - 0.35), V(c.x, c.y, ZB - 0.05), X, DARK)
    push("bearing shoe", rect(1.6, 1.6), V(c.x, c.y, ZB - 0.05), V(c.x, c.y, ZB + 0.35), X, DARK)
  end
  local c = (corner(1, 0) + corner(4, 0)) * 0.5
  push("masonry base", rect(33, 33), V(c.x, c.y, 0.02), V(c.x, c.y, 0.25), X, STONE)
end

-- ------------------------------------------------------------------ great arch between two legs, in the plane of the leg faces
local function arch()
  local up = unit(V(0, outer(0) - outer(Z1), Z1))
  local n = unit(X:cross(up)) -- outwards, to the south
  local lean = 1 / up.z
  local function P(x, z, off) return V(x, -outer(z), z) + n * off end
  local zc, r1, r2, RISE = 4.4, 33.9, 36.9, 0.975
  local N = 64
  local function ring(ra, rb, off, t, name, mat) -- segment of a flat ring
    local p, y0 = {}, P(0, 0, off)
    local x, y = frame(n)
    local a0 = 0.02
    local function add(r, a)
      local q = P(r * cos(a), zc + r * sin(a) * RISE, off) - y0
      p[#p + 1] = {q:dot(x), q:dot(y)}
    end
    for i = 0, N do add(rb, a0 + (pi - 2 * a0) * i / N) end
    for i = N, 0, -1 do add(ra, a0 + (pi - 2 * a0) * i / N) end
    emit(name, extrude(profile.polygon(p), y0 - n * (t / 2), y0 + n * (t / 2)), mat)
  end
  for _, off in ipairs{-0.9, 0.9} do
    ring(r1, r1 + 0.30, off, 0.05, "arch web", IRON); ring(r2 - 0.30, r2, off, 0.05, "arch web", IRON)
  end
  ring(r1 - 0.05, r1, 0, 2.3, "arch flange", IRON); ring(r2, r2 + 0.05, 0, 2.3, "arch flange", IRON)
  local M = 44
  local a0 = 0.02
  local function A(i, r) local a = a0 + (pi - 2 * a0) * i / M; return r * cos(a), zc + r * sin(a) * RISE end
  for i = 0, M do
    local xa, za = A(i, r1 + 0.05); local xb, zb = A(i, r2 - 0.05)
    push("arch post", rect(0.16, 0.16), P(xa, za, 0.9), P(xb, zb, 0.9), X, IRON)
    push("arch post", rect(0.16, 0.16), P(xa, za, -0.9), P(xb, zb, -0.9), X, IRON)
    if i < M then
      local xc, zd = A(i + 1, r2 - 0.15); local xe, ze = A(i + 1, r1 + 0.15); local xf, zf = A(i, r1 + 0.15); local xg, zg = A(i, r2 - 0.15)
      push("arch lattice", rect(0.10, 0.03), P(xf, zf, 0.95), P(xc, zd, 0.95), n:cross(X), DARK)
      push("arch lattice", rect(0.10, 0.03), P(xg, zg, 0.91), P(xe, ze, 0.91), n:cross(X), DARK)
    end
  end
  -- spandrels: posts from the arch up to the platform girder, small arches between their heads
  local zt = Z1 - 6.2
  for i = -9, 9 do
    local x = i * 2.6
    local q = r2 * r2 - x * x
    if q > 0 then
      local z0 = zc + sqrt(q) * RISE + 0.05
      if z0 < zt - 0.8 and abs(x) < inner((z0 + zt) / 2) - 0.8 then
        push("spandrel post", rect(0.22, 0.22), P(x, z0, 0.8), P(x, zt, 0.8), X, IRON)
      end
    end
  end
end

-- ------------------------------------------------------------------ platforms
-- one side: lattice girder under the deck, consoles, frieze, railing; repeated four times
local function platform(z, depth, over, bay, rail)
  local function side()
    local h0, h1 = outer(z - depth) + 0.2, outer(z) + 0.2
    local y0 = -max(h0, h1)
    local L = -y0
    for _, zz in ipairs{z - depth, z - 0.55} do
      push("platform girder chord", rect(0.55, 0.10), V(-L, y0, zz), V(L, y0, zz), Y, IRON)
      push("platform girder chord", rect(0.10, 0.45), V(-L, y0, zz), V(L, y0, zz), Y, IRON)
    end
    local m = V(0, y0, z - 0.55 - (depth - 0.55) / 2)
    local half = (depth - 0.55) / 2 - 0.05
    for r, o in ipairs{0.07, 0.10} do
      push("platform girder lattice", lacing(2 * L - 0.3, half, 0.16, half), m - Y * o, m - Y * (o + 0.025), r == 1 and X or X * -1, DARK)
    end
    local n = floor(2 * L / bay)
    for i = 0, n do
      local x = -L + i * 2 * L / n
      push("platform post", rect(0.20, 0.26), V(x, y0 - 0.02, z - depth), V(x, y0 - 0.02, z - 0.6), X, IRON)
      -- console carrying the gallery
      plate("console", {V(x, y0 - 0.15, z - 0.35), V(x, y0 - over, z - 0.35), V(x, y0 - over, z - 0.75), V(x, y0 - over * 0.55, z - 1.25), V(x, y0 - 0.15, z - 2.7)}, X, 0.12, IRON)
    end
    local E = L + over
    push("gallery deck", rect(E - 0.1 - (L - 2.5), 0.30), V(-E, -(E - 0.1 + L - 2.5) / 2, z - 0.18), V(E - (E - 0.1 - (L - 2.5)), -(E - 0.1 + L - 2.5) / 2, z - 0.18), Y, DARK)
    push("frieze", rect(0.08, 1.0), V(-E, -E, z - 0.42), V(E, -E, z - 0.42), Y, IRON)
    push("cornice", rect(0.34, 0.12), V(-E - 0.1, -E - 0.02, z + 0.14), V(E + 0.1, -E - 0.02, z + 0.14), Y, IRON)
    push("cornice", rect(0.24, 0.10), V(-E, -E - 0.02, z - 0.97), V(E, -E - 0.02, z - 0.97), Y, IRON)
    -- railing: rail, lattice panel in one part, posts
    push("railing", rect(0.12, 0.08), V(-E, -E, z + 0.2 + rail), V(E, -E, z + 0.2 + rail), Y, IRON)
    for r = 1, 2 do
      push("railing lattice", lacing(2 * E - 0.2, rail / 2 - 0.05, 0.05, rail * 0.6), V(0, -E - 0.02 * r, z + 0.2 + rail / 2), V(0, -E - 0.02 * r - 0.012, z + 0.2 + rail / 2), r == 1 and X or X * -1, DARK)
    end
    local k = floor(2 * E / (bay / 2))
    for i = 0, k do local x = -E + i * 2 * E / k; push("railing post", rect(0.09, 0.09), V(x, -E, z + 0.2), V(x, -E, z + 0.2 + rail), X, IRON) end
    -- inner edge of the deck
    push("deck beam", rect(0.3, 0.8), V(-L + 2.4, -L + 2.4, z - 0.75), V(L - 2.4, -L + 2.4, z - 0.75), Y, DARK)
  end
  around("platform " .. floor(z), side)
end

-- ------------------------------------------------------------------ shaft above the second platform
-- sections, metres: chord 2 L 200x16 and a plate 450x16, diagonals 2 L 160x15, struts 2 L 120x12, gusset 14
local G = 0.014
local SEC = {diagonal = {0.160, 0.015}, strut = {0.120, 0.012}}
local NAME = {diagonal = "diagonal L 160x160x15", strut = "strut L 120x120x12"}
-- two angles back to back over the gusset; u across the member in the face, v along the normal
local function pair(kind, a, b, n, turned)
  local l, t = SEC[kind][1], SEC[kind][2]
  local d = unit(b - a)
  local u = unit(n:cross(d)) * (turned or 1)
  for _, s in ipairs{1, -1} do
    local flip = (u:cross(n * s)):dot(d) > 0
    local key = kind .. (flip and "+" or "-")
    local g = l * 0.5
    local prof = poly(key, function()
      local p = {{-g, 0}, {l - g, 0}, {l - g, t}, {-g + t, t}, {-g + t, l}, {-g, l}}
      if flip then return p end
      local q = {}
      for i = 1, 6 do q[i] = {p[7 - i][1], -p[7 - i][2]} end
      return q
    end)
    push(NAME[kind], prof, a + n * (s * G / 2), b + n * (s * G / 2), u, IRON)
  end
end
local LEVELS = {}
do
  local z, h = Z2 + 4.6, 10.4
  LEVELS[1] = z
  while z + h < ZM - 3 do z = z + h; h = h * 0.965; LEVELS[#LEVELS + 1] = z end
  LEVELS[#LEVELS + 1] = ZM
end
-- a chord length runs over two panels, straight through the node in its middle
local function node(k, i)
  if i % 2 == 1 or i >= #LEVELS then return corner(k, LEVELS[i]) end
  local a, b = LEVELS[i - 1], LEVELS[i + 1]
  local t = (LEVELS[i] - a) / (b - a)
  return corner(k, a) * (1 - t) + corner(k, b) * t
end
local S0 = {diagonal = 0.33, strut = 0.17} -- from the node to the end of the member
local JL, JF = 2, 1 -- the riveted joint: level and face, at the inner chord of the south face
local SKIP -- members that end in the riveted joint are built with it

local function chordset(name, a, b, u, n) -- u into the face, n normal: plate on the edge, two angles over the gusset
  local d = unit(b - a)
  for _, s in ipairs{1, -1} do
    local flip = (u:cross(n * s)):dot(d) > 0
    local prof = poly("chord" .. (flip and "+" or "-"), function()
      local p = {{-0.1, 0}, {0.1, 0}, {0.1, 0.016}, {-0.084, 0.016}, {-0.084, 0.2}, {-0.1, 0.2}}
      if flip then return p end
      local q = {}
      for i = 1, 6 do q[i] = {p[7 - i][1], -p[7 - i][2]} end
      return q
    end)
    push("chord L 200x200x16", prof, a + n * (s * G / 2), b + n * (s * G / 2), u, IRON)
  end
  push("chord plate 450x16", rect(0.016, 0.450), a - u * 0.108, b - u * 0.108, u, IRON)
end

local function gusset(p, u, v, n, side)
  local e = side and G / 2 + 0.0158 or -0.09 -- a side face ends on the flat of the chord angle
  local q = {{e, -0.62}, {0.16, -0.62}, {0.72, -0.44}, {0.86, -0.10}, {0.86, 0.10}, {0.72, 0.44}, {0.16, 0.62}, {e, 0.62}}
  local t = {}
  for i, c in ipairs(q) do t[i] = p + u * c[1] + v * c[2] end
  plate("gusset plate 14", t, n, G, IRON)
end

local function shaft_face(a0, b0, a1, b1, top, skip, side) -- one panel: struts at the top, crossing diagonals, gussets
  local n = unit((b0 - a0):cross(a1 - a0))
  local ds, st = S0.diagonal, S0.strut
  local m = (a0 + b1 + a1 + b0) * 0.25
  for _, q in ipairs{{a0, 1}, {b0, -1}, {a1, 1}, {b1, -1}} do
    if not (skip and skip(q[1])) then
      local d = unit(m - q[1])
      pair("diagonal", q[1] + d * ds, m - d * 0.09, n)
    end
  end
  local h, v = unit(b0 - a0), unit((a1 + b1) - (a0 + b0))
  plate("crossing plate 14", {m - h * 0.62 - v * 0.2, m - h * 0.2 - v * 0.5, m + h * 0.2 - v * 0.5, m + h * 0.62 - v * 0.2, m + h * 0.62 + v * 0.2, m + h * 0.2 + v * 0.5, m - h * 0.2 + v * 0.5, m - h * 0.62 + v * 0.2}, n, G, IRON)
  if top then
    local d = unit(b1 - a1)
    if not (skip and skip(b1)) then pair("strut", a1 + d * st, b1 - d * st, n) end
  end
  for i, q in ipairs{{a1, h, a1 - a0}, {b1, h * -1, b1 - b0}} do
    if not (skip and skip(q[1])) then gusset(q[1], q[2], unit(q[3]), n, side == true or side == i) end
  end
end

-- the riveted joint: everything that meets at one node, with its rivets; returns its frame
local NODE = node(2, JL)
local function nodeframe()
  local f = FACES[JF]
  local a0, b0, a1, b1 = node(1, JL - 1), node(2, JL - 1), node(1, JL), node(2, JL)
  local a2, b2 = node(1, JL + 1), node(2, JL + 1)
  if pass < 4 then return a0, b0, a1, b1, a2, b2 end
  -- laid flat for the drawing: seen from outside, up the tower is up the sheet
  local n = unit((b0 - a0):cross(a1 - a0))
  local r = unit(b1 - a1)
  local u = n:cross(r)
  local function M(q) local d = q - b1; return V(d:dot(r), d:dot(u), d:dot(n) + 0.225) end
  return M(a0), M(b0), M(a1), M(b1), M(a2), M(b2)
end
local function riveted()
  local a0, b0, a1, b1, a2, b2 = nodeframe()
  local n = unit((b0 - a0):cross(a1 - a0))
  local h = unit(a1 - b1) -- into the face
  local v = h:cross(n)
  if v:dot(b2 - b1) < 0 then v = v * -1 end
  local p = b1
  local holes = {}
  local heads = 0
  local made = {}
  -- rivet: shank and both snap heads turned in one piece
  local function rivet(at, dir, grip, d, key)
    if not made[key] then
      local r, R, hh = d / 2, d * 0.8, d * 0.62
      local q = {{0, 0}}
      for i = 1, 5 do local a = i / 5 * pi / 2; q[#q + 1] = {R * sin(a), hh * (1 - cos(a))} end
      q[#q + 1] = {r, hh}; q[#q + 1] = {r, hh + grip}
      for i = 5, 1, -1 do local a = i / 5 * pi / 2; q[#q + 1] = {R * sin(a), hh + grip + hh * cos(a)} end
      q[#q + 1] = {0, 2 * hh + grip}
      -- the engine wants the axis on its 0.1 mm grid
      local function grid(w) local g = function(c) return floor(c * 1e4 + 0.5) / 1e4 end; return V(g(w.x), g(w.y), g(w.z)) end
      local o, ax = grid(dir * (-grip / 2 - hh)), grid(dir)
      made[key] = define_component(key, {{name = key, form = revolve_axis(q, o, o + ax), material = RIVET}})
    end
    place(made[key], at)
  end
  local function L(x, y) return p + h * x + v * y end
  -- the two diagonals and the strut, whole up to their other ends
  local function member(kind, to, off, count, pitch, d, edge)
    local dir = unit(to - p)
    if pass == 4 then to = p + dir * 1.45; off = 0 end
    local a = p + dir * S0[kind]
    pair(kind, a, to - dir * off, n, kind == "diagonal" and dir:dot(v) < 0 and -1 or 1)
    local grip = G + 2 * SEC[kind][2]
    for i = 0, count - 1 do
      local c = a + dir * (edge + i * pitch)
      rivet(c, n, grip, d, "rivet d" .. floor(d * 1000 + 0.5) .. " x " .. floor(grip * 1000 + 0.5))
      holes[#holes + 1] = {c, d / 2}
    end
    -- packing washers between the angles, a rivet each
    local len = (to - dir * off - a):length()
    for i = 1, floor(len / 1.1) - 1 do
      local c = a + dir * (0.6 + i * 1.1)
      if (c - a):length() < len - 0.3 then
        push("packing plate 14", rect(0.10, 0.12), c - n * (G / 2 + 0.0002), c + n * (G / 2 + 0.0002), dir, IRON)
        rivet(c, n, grip, d, "rivet d" .. floor(d * 1000 + 0.5) .. " x " .. floor(grip * 1000 + 0.5))
      end
    end
  end
  local m1, m2 = (a0 + b1 + a1 + b0) * 0.25, (a1 + b2 + a2 + b1) * 0.25
  member("diagonal", m1, 0.09, 6, 0.075, 0.022, 0.045)
  member("diagonal", m2, 0.09, 6, 0.075, 0.022, 0.045)
  member("strut", a1, S0.strut, 5, 0.070, 0.020, 0.040)
  -- gusset to chord: two staggered rows; the chord plate to the angles beyond
  local cd = unit(b2 - b0)
  local grip = G + 0.032
  for i = -7, 7 do
    for r, x in ipairs{-0.035, 0.045} do
      local y = i * 0.080 + (r == 2 and 0.040 or 0)
      if abs(y) < 0.59 then
        local c = p + h * x + cd * y
        rivet(c, n, grip, 0.022, "rivet d22 x 46")
        holes[#holes + 1] = {c, 0.011}
      end
    end
  end
  local reach = pass == 4 and 6 or 11
  for i = -reach, reach do
    for _, s in ipairs{-1, 1} do
      rivet(p - h * 0.100 + n * (s * 0.120) + cd * (i * 0.16), h, 0.032, 0.022, "rivet d22 x 32")
    end
  end
  -- gusset, its outline following the members
  local pts = {}
  local function add(q) pts[#pts + 1] = q end
  local function ends(to, kind, count, pitch, edge, half)
    local dir = unit(to - p)
    local w = n:cross(dir)
    local e = p + dir * (S0[kind] + edge * 2 + (count - 1) * pitch)
    return e + w * half, e - w * half
  end
  local e1, f1 = ends(m1, "diagonal", 6, 0.075, 0.045, 0.11)
  local e2, f2 = ends(m2, "diagonal", 6, 0.075, 0.045, 0.11)
  local e3, f3 = ends(a1, "strut", 5, 0.070, 0.040, 0.085)
  local all = {p - h * 0.09 - cd * 0.62, p + h * 0.10 - cd * 0.62, p - h * 0.09 + cd * 0.62, p + h * 0.10 + cd * 0.62, e1, f1, e2, f2, e3, f3}
  local flat = {}
  for i, q in ipairs(all) do local d = q - p; flat[i] = {d:dot(h), d:dot(v)} end
  table.sort(flat, function(a, b) return a[1] < b[1] or (a[1] == b[1] and a[2] < b[2]) end)
  local function half(step, from, to)
    local o = {}
    for i = from, to, step do
      local c = flat[i]
      while #o >= 2 and (o[#o][1] - o[#o - 1][1]) * (c[2] - o[#o - 1][2]) - (o[#o][2] - o[#o - 1][2]) * (c[1] - o[#o - 1][1]) <= 0 do o[#o] = nil end
      o[#o + 1] = c
    end
    o[#o] = nil
    return o
  end
  local hu = half(1, 1, #flat)
  for _, c in ipairs(half(-1, #flat, 1)) do hu[#hu + 1] = c end
  for i, c in ipairs(hu) do pts[i] = L(c[1], c[2]) end
  plate("gusset plate 14", pts, n, G + 0.0004, IRON) -- pressed against the angles
end

local function shaft()
  local rail = {}
  for k = 1, 4 do
    for i = 1, #LEVELS - 1, 2 do
      local c0, c1 = node(k, i), node(k, min(i + 2, #LEVELS))
      local s = (k == 1 or k == 3) and 1 or -1
      chordset("chord", c0, c1, X * s, k <= 2 and Y * -1 or Y)
    end
    -- foot: down through the second platform on to the leg below
    chordset("chord", corner(k, Z2 - 3.3), corner(k, LEVELS[1]), X * ((k == 1 or k == 3) and 1 or -1), k <= 2 and Y * -1 or Y)
  end
  for j, f in ipairs(FACES) do
    local a, b, c = node(f[1], 1), node(f[2], 1), node(f[1], 2)
    local d, n = unit(b - a), unit((b - a):cross(c - a))
    pair("strut", a + d * S0.strut, b - d * S0.strut, n)
    gusset(a, d, unit(c - a), n, j == 2 or j == 4); gusset(b, d * -1, unit(node(f[2], 2) - b), n, j == 2 or j == 4)
  end
  for i = 1, #LEVELS - 1 do
    for j, f in ipairs(FACES) do
      local a0, b0, a1, b1 = node(f[1], i), node(f[2], i), node(f[1], i + 1), node(f[2], i + 1)
      shaft_face(a0, b0, a1, b1, true, record and SKIP and j == JF and function(q) return (q - NODE):length() < 0.01 end, j == 2 or j == 4)
    end
  end
end

local function spire()
  S0.diagonal, S0.strut = 0.52, 0.36 -- narrower panels, steeper diagonals
  local z, h = ZM, 7.4
  while z < Z3 - 8 do
    local z1 = min(z + h, Z3 - 6)
    if Z3 - 6 - z1 < 3 then z1 = Z3 - 6 end
    local o0, o1 = outer(z), outer(z1)
    local A0, M0, B0 = V(-o0, -o0, z), V(0, -o0, z), V(o0, -o0, z)
    local A1, M1, B1 = V(-o1, -o1, z1), V(0, -o1, z1), V(o1, -o1, z1)
    chordset("chord", A0, A1, X, Y * -1); chordset("chord", M0, M1, X, Y * -1)
    shaft_face(A0, M0, A1, M1, true); shaft_face(M0, B0, M1, B1, true, nil, 2)
    z = z1; h = max(4.6, h * 0.94)
  end
end

local function top()
  local z0 = Z3 - 6
  for _, b in ipairs{{z0, 10.6, 0.5}, {z0 + 2.2, 12.6, 0.4}, {Z3 - 0.3, 16.4, 0.3}, {Z3 + 3.3, 13.4, 0.3}, {Z3 + 7.0, 9.6, 0.3}} do
    push("top deck", rect(b[2], b[2]), V(0, 0, b[1]), V(0, 0, b[1] + b[3]), X, DARK)
  end
  push("top core", rect(8.4, 8.4), V(0, 0, z0 + 0.5), V(0, 0, z0 + 2.2), X, IRON)
  push("top core", rect(9.6, 9.6), V(0, 0, z0 + 2.6), V(0, 0, Z3 - 0.3), X, IRON)
  push("cabin", rect(11.4, 11.4), V(0, 0, Z3), V(0, 0, Z3 + 3.3), X, IRON)
  push("cabin", rect(7.6, 7.6), V(0, 0, Z3 + 3.6), V(0, 0, Z3 + 7.0), X, IRON)
  emit("cupola", revolve_axis({{0, 0}, {3.6, 0}, {3.4, 3.2}, {2.7, 5.4}, {1.6, 7.0}, {1.3, 7.4}, {1.3, 10.6}, {1.7, 10.7}, {1.7, 11.1}, {0.7, 12.4}, {0, 12.6}}, V(0, 0, Z3 + 7.3), V(0, 0, Z3 + 19.9)), IRON)
  emit("mast", revolve_axis({{0, 0}, {0.65, 0}, {0.6, 12}, {0.35, 12.1}, {0.3, 24}, {0.12, 24.1}, {0.1, 34.4}, {0, 34.4}}, V(0, 0, Z3 + 19.5), V(0, 0, 330)), DARK)
end

-- ------------------------------------------------------------------ what is built in which pass
if pass <= 1 then
  push("plaza", rect(236, 236), V(0, 0, -0.35), V(0, 0, 0.02), X, PAVE)
  around("piers", piers)
  around("leg to the first platform", function() leg({ZB + 0.35, 16.5, 28.5, 40.5, Z1 - 5.4}, 1.0, 0.16) end)
  around("great arch", arch)
end
if pass == 0 or pass == 2 then
  around("leg to the second platform", function() leg({Z1 - 5.4, 69.5, 82, 94, 105, Z2 - 3.6}, 0.8, 0.13) end)
  platform(Z1, 5.6, 2.4, 2.6, 1.3)
  platform(Z2, 3.8, 1.8, 2.2, 1.3)
  local plain = define_component("shaft leg", collect(shaft))
  for k = 1, 3 do place(plain, V(0, 0, 0), k * pi / 2) end
  SKIP = true
  for _, f in ipairs(collect(shaft)) do part(f.name, f.form, f.material) end
  riveted()
  around("spire", spire)
  top()
elseif pass > 2 then
  local CH = pass == 4 and 1.05 or 2.4
  local _, b0, a1, b1, _, b2 = nodeframe()
  local n = unit((b1 - a1):cross(b2 - b1))
  if pass == 3 then n = Y * -1 end
  local h = pass == 4 and unit(a1 - b1) or X * -1
  chordset("chord", b1 - unit(b1 - b0) * CH, b1 + unit(b2 - b1) * CH, h, n)
  riveted()
end
