-- Run with lua tests/bridge.lua from the repository root.
-- All bridge files are held in memory. No real Aegisub profile is used.
local macros, files, undos = {}, {}, 0
local old_open = io.open
aegisub = {
    decode_path = function(p) return p end,
    register_macro = function(n, _, fn) macros[n:match("^Kadr/([^%.]+)")] = fn end,
    project_properties = function() return {video_position=12, video_file="C:\\Anime\\01.mkv"} end,
    ms_from_frame = function(f) return f*40 end,
    frame_from_ms = function(ms) return math.floor(ms/40) end,
    video_size = function() return 4, 2 end,
    get_frame = function(n)
        return {getPixel=function(_,x,y) return n,x,y end}
    end,
    set_undo_point = function() undos=undos+1 end,
    dialog = {display=function(_,buttons) return buttons[1] end},
}
dofile("automation/kadr.lua")
io.open = function(path,mode)
    if mode=="rb" and not files[path] then return nil end
    return {
        read=function() return files[path] end,
        write=function(_,bytes) files[path]=bytes; return true end,
        close=function() return true end
    }
end
local subs={
    {class="info",raw="ScriptType: v4.00+"},
    {class="style",name="Default",raw="Style: Default,Arial,40,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,2,20,20,20,1"},
    {class="dialogue",start_time=0,end_time=1000,text="Hello",raw="Dialogue: 0,0:00:00.00,0:00:01.00,Default,,0,0,0,,Hello"}
}
subs.append=function(row) table.insert(subs,row) end
local function get(key) return assert(files["?user/kadr-"..key],key) end
macros["1a"](subs,{3},3)
assert(get("context.json"):find('"selection":[1]',1,true))
assert(get("frame.bmp"):sub(1,2)=="BM")
assert(get("frame-1.bmp"):sub(1,2)=="BM")
files["?user/kadr-result.ass"]=get("source.ass"):gsub("Hello","Привет")
files["?user/kadr-result.rev"]=get("context.json"):match('"revision":"([^"]+)"')
subs[3].text="Local edit"
assert(not pcall(macros["2"],subs))
assert(undos==0)
subs[3].text="Hello"
local accept = aegisub.dialog.display
aegisub.dialog.display = function(_, buttons) return buttons[2] end
macros["2"](subs)
assert(undos==0 and subs[3].text=="Hello" and subs[3].raw:match("Hello$"))
aegisub.dialog.display = accept
macros["2"](subs)
assert(undos==1 and subs[3].text=="Привет")
io.open=old_open
print("PASS: mock Aegisub -> BMP + ASS -> conflict -> import")

-- Structural edits must follow the original row's extra data.
io.open = function(path,mode)
    if mode=="rb" and not files[path] then return nil end
    return {read=function() return files[path] end,
        write=function(_,bytes) files[path]=bytes; return true end,
        close=function() return true end}
end
subs.delete=function(i) table.remove(subs,i) end
subs[4]={class="dialogue",text="Second",raw=subs[3].raw:gsub("Привет","Second"),extra={label="B"}}
macros["1"](subs,{4},4)
local rev=get("context.json"):match('"revision":"([^"]+)"')
files["?user/kadr-result.rev"]=rev
files["?user/kadr-result.ids"]=rev.."\n2"
files["?user/kadr-result.ass"]=get("source.ass"):gsub("Dialogue: [^\n]+Привет\n",""):gsub("ScriptType: v4.00%+","ScriptType: v4.00+\nTitle: Demo")
macros["2"](subs)
assert(subs[3].text=="Second" and subs[3].extra.label=="B" and subs[4].key=="Title" and #subs==4)
io.open=old_open
print("PASS: structural edits + extra data")
