-- Kadr | Aegisub Automation 4, Lua 5.1. No shell, network or external modules.
script_name = "Kadr MCP"
script_description = "Обмен субтитрами и позицией видео с Kadr"
script_author = "Kadr"
script_version = "0.3.0"

local style_format = "Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding"
local event_format = "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text"

local function path(suffix)
    return aegisub.decode_path("?user/kadr-" .. suffix)
end

local function read(suffix)
    local f = io.open(path(suffix), "rb")
    if not f then return "" end
    local contents = f:read("*a")
    f:close()
    return contents or ""
end

local function write(suffix, data)
    local f, why = io.open(path(suffix), "wb")
    assert(f, why)
    local ok, err = f:write(data)
    local closed, reason = f:close()
    assert(ok, err)
    assert(closed, reason)
end

local function quote(s)
    return '"' .. s:gsub('[%c\\"]', function(c)
        if c == '"' or c == '\\' then return '\\' .. c end
        return string.format("\\u%04x", c:byte())
    end) .. '"'
end

local function snapshot(subs)
    local info, styles, events = {"[Script Info]"}, {"[V4+ Styles]", style_format}, {"[Events]", event_format}
    local ids, style_ids, originals = {}, {}, {}
    for i = 1, #subs do
        local row = subs[i]
        if row.class == "info" then
            info[#info + 1] = row.raw
        elseif row.class == "style" then
            assert(not style_ids[row.name], "Повторяется имя стиля: " .. row.name)
            style_ids[row.name] = i
            styles[#styles + 1] = row.raw
            originals[i] = row.raw
        elseif row.class == "dialogue" then
            ids[#ids + 1] = i
            -- Aegisub may include internal {=...} extra-data references in raw.
            -- Preserve extra data on the Lua object instead of translating it.
            local prefix = assert(row.raw:match("^([^,]*,[^,]*,[^,]*,[^,]*,[^,]*,[^,]*,[^,]*,[^,]*,[^,]*,)"))
            originals[i] = prefix .. row.text
            events[#events + 1] = originals[i]
        end
    end
    return table.concat(info, "\n") .. "\n\n" .. table.concat(styles, "\n")
        .. "\n\n" .. table.concat(events, "\n") .. "\n", ids, style_ids, originals
end

local function le(n, size)
    local bytes = {}
    for i = 1, size do
        bytes[i] = string.char(n % 256)
        n = math.floor(n / 256)
    end
    return table.concat(bytes)
end

-- arch1t3cht feature_12 exposes three RGB components. Some older builds
-- expose only a packed number; in those use the ASS-formatted BGR string.
local function pixel_reader(frame)
    for _, method in ipairs({"getPixel", "getPixelFormatted"}) do
        local fn = frame[method]
        if type(fn) == "function" then
            for _, with_self in ipairs({true, false}) do
                local get = with_self and function(x,y) return fn(frame,x,y) end or fn
                local ok, r, g, b = pcall(get, 0, 0)
                if ok and type(r) == "number" and type(g) == "number" and type(b) == "number" then
                    return function(x,y)
                        local red, green, blue = get(x,y)
                        return string.char(blue, green, red)
                    end
                elseif ok and type(r) == "string" and r:match("%x%x%x%x%x%x&?$") then
                    return function(x,y)
                        local blue, green, red = get(x,y):match("(%x%x)(%x%x)(%x%x)&?$")
                        return string.char(tonumber(blue,16), tonumber(green,16), tonumber(red,16))
                    end
                end
            end
        end
    end
    error("Нет совместимого метода getPixel / getPixelFormatted.")
end

local function frame_bmp(frame_number, suffix)
    assert(aegisub.get_frame, "Эта сборка Aegisub не предоставляет get_frame.")
    local w, h = aegisub.video_size()
    assert(w and h and w > 0 and h > 0, "Видео не открыто.")
    local frame = assert(aegisub.get_frame(frame_number), "Кадр недоступен.")
    local read_pixel = pixel_reader(frame)
    local factor = math.min(1, 960 / w, 540 / h)
    local width, height = math.max(1,math.floor(w*factor)), math.max(1,math.floor(h*factor))
    local padding = string.rep("\0", (-width*3) % 4)
    local bytes = (width * 3 + #padding) * height
    local rows = {"BM" .. le(54 + bytes,4) .. le(0,4) .. le(54,4)
        .. le(40,4) .. le(width,4) .. le(height,4) .. le(1,2) .. le(24,2)
        .. le(0,4) .. le(bytes,4) .. le(0,16)}
    local columns, pixels = {}, {}
    for x = 1, width do columns[x] = math.floor((x - 0.5) * w / width) end
    for y = height, 1, -1 do
        local sy = math.floor((y - 0.5) * h / height)
        for x = 1, width do pixels[x] = read_pixel(columns[x], sy) end
        rows[#rows + 1] = table.concat(pixels) .. padding
    end
    write(suffix, table.concat(rows))
end

local function export_project(subs, selected, active, include_selection)
    local doc, ids = snapshot(subs)
    local index, selection = {}, {}
    for ordinal, id in ipairs(ids) do index[id] = ordinal end
    for _, id in ipairs(selected) do
        if index[id] then selection[#selection + 1] = index[id] end
    end
    local revision = os.time() .. "-" .. math.floor(os.clock() * 1000000) .. "-" .. math.random(1000000000)
    local fields = {'"revision":' .. quote(revision), '"selection":[' .. table.concat(selection, ",") .. ']'}
    if index[active] then fields[#fields + 1] = '"active":' .. index[active] end
    local props = aegisub.project_properties and aegisub.project_properties() or {}
    local video = props.video_file
    if type(video) == "string" and video ~= "" and video:sub(1,1) ~= "?" then
        if not video:match("^%a:[/\\]") and not video:match("^[/\\]") then
            video = aegisub.decode_path("?video") .. "/" .. video:match("[^/\\]+$")
        end
        fields[#fields + 1] = '"video":' .. quote(video)
    end
    if type(props.video_position) == "number" and props.video_position >= 0 and aegisub.ms_from_frame then
        local ms = aegisub.ms_from_frame(props.video_position)
        if ms then fields[#fields + 1] = '"time_ms":' .. math.max(0, math.floor(ms)) end
    end
    -- Invalidate the previous context before changing the source. Publish context last.
    write("context.json", "")
    write("result.rev", "")
    write("source.ass", doc)
    local failure, frames = nil, {}
    if not aegisub.get_frame then
        failure = "Эта сборка Aegisub не предоставляет get_frame."
    else
        if type(props.video_position) == "number" and props.video_position >= 0 then
            local ok, err = pcall(frame_bmp, props.video_position, "frame.bmp")
            if ok then fields[#fields + 1] = '"frame_file":"kadr-frame.bmp"'
            else failure = tostring(err) end
        end
        if include_selection then
            for n = 1, math.min(6, #selection) do
                local row = subs[ids[selection[n]]]
                local ms = math.floor((row.start_time + row.end_time) / 2)
                local frame = aegisub.frame_from_ms(ms)
                if not frame or frame < 0 then failure = "Нет таймкодов видео." break end
                local suffix = "frame-" .. n .. ".bmp"
                local ok, err = pcall(frame_bmp, frame, suffix)
                if not ok then failure = tostring(err) break end
                frames[#frames + 1] = '{"time_ms":' .. ms .. ',"file":"kadr-' .. suffix .. '"}'
            end
        end
    end
    if #frames > 0 then fields[#fields + 1] = '"frames":[' .. table.concat(frames, ",") .. ']' end
    if failure then fields[#fields + 1] = '"frame_error":' .. quote(failure) end
    write("context.json", "{" .. table.concat(fields, ",") .. "}\n")
    if aegisub.set_status_text then
        aegisub.set_status_text("Kadr: передано строк — " .. #ids .. ", выделено — " .. #selection
            .. (failure and " · " .. failure or ""))
    end
end

local function split(line, count)
    local fields, pos = {}, 1
    for i = 1, count - 1 do
        local comma = assert(line:find(",", pos, true), "Повреждённая строка ASS")
        fields[i], pos = line:sub(pos, comma - 1), comma + 1
    end
    fields[count] = line:sub(pos)
    return fields
end

local function number(s)
    local n = tonumber(s)
    assert(n and math.abs(n) < 2147483648, "Некорректное число ASS: " .. s)
    return n
end

local function time(s)
    local h, m, sec, cs = s:match("^(%d+):(%d%d):(%d%d)%.(%d%d)$")
    assert(h and tonumber(m) < 60 and tonumber(sec) < 60, "Некорректное время: " .. s)
    return number(h) * 3600000 + m * 60000 + sec * 1000 + cs * 10
end

local function style(f, row)
    row.class, row.section = "style", "[V4+ Styles]"
    row.name, row.fontname, row.fontsize = f[1], f[2], number(f[3])
    row.color1, row.color2, row.color3, row.color4 = f[4], f[5], f[6], f[7]
    row.bold, row.italic = number(f[8]) ~= 0, number(f[9]) ~= 0
    row.underline, row.strikeout = number(f[10]) ~= 0, number(f[11]) ~= 0
    row.scale_x, row.scale_y = number(f[12]), number(f[13])
    row.spacing, row.angle = number(f[14]), number(f[15])
    row.borderstyle, row.outline, row.shadow = number(f[16]), number(f[17]), number(f[18])
    row.align, row.margin_l, row.margin_r = number(f[19]), number(f[20]), number(f[21])
    row.margin_t, row.margin_b, row.encoding = number(f[22]), number(f[22]), number(f[23])
    row.relative_to = row.relative_to or 2
    return row
end

local function event(f, row, comment)
    row.class, row.section = "dialogue", "[Events]"
    row.comment, row.layer = comment, number(f[1])
    row.start_time, row.end_time = time(f[2]), time(f[3])
    row.style, row.actor = f[4], f[5]
    row.margin_l, row.margin_r = number(f[6]), number(f[7])
    row.margin_t, row.margin_b = number(f[8]), number(f[8])
    row.effect, row.text = f[9], f[10]
    return row
end

local function copy_row(subs, id)
    local copy = {}
    if id then
        for key, value in pairs(subs[id]) do copy[key] = value end
    end
    return copy
end

local function import_project(subs)
    local revision = read("result.rev"):match("^%s*([%w%-]+)%s*$")
    assert(revision, "Нет опубликованных правок Kadr.")
    local context = read("context.json")
    assert(context:match('^{"revision":"([%w%-]+)"') == revision, "Правки относятся к другому снимку.")
    local doc, ids, style_ids, originals = snapshot(subs)
    assert(doc == read("source.ass"), "Субтитры изменились. Сначала передайте новый снимок в Kadr.")
    local result = read("result.ass"):gsub("^\239\187\191", ""):gsub("\r\n", "\n")
    assert(read("context.json") == context and read("result.rev"):match("^%s*([%w%-]+)%s*$") == revision,
        "Снимок изменился во время чтения.")
    local header = assert(result:match("^(%[Script Info%]\n.-%[V4%+ Styles%]\n)"))
    local changes, seen, ordinal, section = {}, {}, 0, "style"
    local summary, remove, info, consumed = {}, {}, {}, {}
    local mapping = read("result.ids")
    local order = {}
    if mapping ~= "" then
        local rev, csv = mapping:match("^([%w%-]+)\n([%d,]*)$")
        assert(rev == revision, "Устаревшая карта строк")
        for n in csv:gmatch("%d+") do
            local index = tonumber(n)
            assert(index <= #ids and not consumed[index], "Повреждённая карта строк")
            if index > 0 then consumed[index] = true end
            order[#order+1] = index
        end
    end
    for i=1,#subs do
        if subs[i].class=="info" then
            local key = assert(subs[i].raw:match("^([^:]+):")):lower()
            assert(not info[key], "Повтор ключа Script Info")
            info[key]=i
        end
    end
    for line in header:gmatch("[^\n]+") do
        if line~="[Script Info]" and line~="[V4+ Styles]" then
            local key,value=line:match("^([^:]+):%s*(.*)$")
            assert(key, "Некорректный Script Info")
            local i=info[key:lower()]
            info[key:lower()]=nil
            if not i or subs[i].raw~=line then
                changes[#changes+1]={id=i,row={class="info",section="[Script Info]",key=key,value=value,raw=line}}
                summary[#summary+1]="− "..(i and subs[i].raw or "").."\n+ "..line
            end
        end
    end
    for _,i in pairs(info) do
        remove[#remove+1]=i
        summary[#summary+1]="− "..subs[i].raw
    end
    for line in result:sub(#header + 1):gmatch("[^\n]+") do
        if line == "[Events]" then
            section = "event"
        elseif line ~= style_format and line ~= event_format then
            local kind, payload = line:match("^(%a+):%s*(.*)$")
            local id, parsed, label
            if section == "style" and kind == "Style" then
                local f = split(payload, 23)
                assert(not seen[f[1]], "Повтор стиля: " .. f[1])
                seen[f[1]] = true
                id, label = style_ids[f[1]], f[1]
                if originals[id] ~= line then parsed = style(f, copy_row(subs, id)) end
            elseif section == "event" and (kind == "Dialogue" or kind == "Comment") then
                ordinal = ordinal + 1
                id, label = ids[ordinal], "#" .. ordinal
                local original = ids[order[ordinal] or ordinal]
                if original ~= id or originals[id] ~= line then
                    parsed = event(split(payload, 10), copy_row(subs, original), kind == "Comment")
                end
            else
                error("Неизвестная строка в результате Kadr: " .. line)
            end
            if parsed then
                parsed.raw = line
                changes[#changes + 1] = {id = id, row = parsed}
                summary[#summary + 1] = label .. "\n− " .. (originals[id] or "") .. "\n+ " .. line
            end
        end
    end
    assert(section=="event" and (mapping=="" and ordinal>=#ids or mapping~="" and ordinal==#order), "Неверное количество реплик")
    for i=ordinal+1,#ids do
        remove[#remove+1]=ids[i]
        summary[#summary+1]="− "..originals[ids[i]]
    end
    for name in pairs(style_ids) do assert(seen[name], "Пропал стиль: " .. name) end
    assert(#changes + #remove > 0, "В результате нет изменений.")
    local answer = aegisub.dialog.display({
        {class="label", label="Kadr · Изменений: " .. (#changes + #remove) .. ". Проверьте перед применением.", x=0, y=0},
        {class="textbox", name="diff", text=table.concat(summary, "\n\n"), x=0, y=1, width=64, height=18}
    }, {"Применить", "Отмена"}, {ok="Применить", cancel="Отмена"})
    if answer ~= "Применить" then return end
    -- New styles shift dialogue indices. Replace existing rows before appending.
    for _, change in ipairs(changes) do
        if change.id then subs[change.id] = change.row end
    end
    table.sort(remove, function(a,b) return a>b end)
    for _,i in ipairs(remove) do subs.delete(i) end
    for _, change in ipairs(changes) do
        if not change.id then subs.append(change.row) end
    end
    aegisub.set_undo_point("Kadr: применить правки")
end

aegisub.register_macro("Kadr/1. Передать в MCP", "Снимок субтитров, выделения и видео", export_project)
aegisub.register_macro("Kadr/1a. Передать с кадрами выделения", "До шести кадров в серединах реплик", function(subs, selected, active)
    export_project(subs, selected, active, true)
end)
aegisub.register_macro("Kadr/2. Проверить и применить", "Просмотр и импорт правок MCP", import_project)
