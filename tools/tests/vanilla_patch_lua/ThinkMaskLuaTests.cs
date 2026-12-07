using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using MoonSharp.Interpreter;

internal static class ThinkMaskLuaTests
{
    internal static void Run(string root)
    {
        string chapter = File.ReadAllText(Path.Combine(root, "think-mask.lua"));
        foreach (bool manual in new[] { false, true })
        foreach (bool continuation in new[] { false, true })
        foreach (bool takeover in new[] { false, true })
        {
            var expected = new List<string>
            {
                $"load:first:{(manual ? "on" : "off")}", "say:first:on", "load:second:on", "say:second:on"
            };
            if (continuation)
                expected.AddRange(new[] { "wait:hold:on", "load:third:on", "say:third:on" });
            if (takeover)
                expected.AddRange(new[] { "wait:show_group:on", "wait:show_group:on" });
            string visible = manual || takeover ? "on" : "off";
            if (visible == "off")
                expected.Add($"off:{(continuation ? "third" : "second")}->normal");
            expected.AddRange(new[] { $"load:normal:{visible}", $"say:normal:{visible}",
                "off:normal->hide_mask", "load:after:off", "say:after:off", "end:off" });
            Check(chapter, expected, manual, continuation, takeover);
        }
        Check(File.ReadAllText(Path.Combine(root, "think-mask-terminal.lua")),
            new[] { "load:last:off", "say:last:on", "off:last->done", "end:off" });
        Console.WriteLine("PASS 9 MoonSharp think-mask routes (direct/branch/loading/wait, manual, delayed parallel, chapter end)");
    }

    private static void Check(string lua, IEnumerable<string> expected,
        bool manual = false, bool continuation = false, bool takeover = false)
    {
        var script = new Script(CoreModules.Preset_Complete);
        script.Globals["manual"] = manual;
        script.Globals["continuation"] = continuation;
        script.Globals["takeover"] = takeover;
        script.DoString(@"
events = {}
modflags = {MANUAL=manual, CONTINUE=continuation, TAKEOVER=takeover}
local visible, node, last_line = 'off', '', ''
local function record(kind) table.insert(events,kind..':'..node..':'..visible) end
os_mask = {
    SetLastPosition=function() end,
    Show=function(value)
        visible = value and 'on' or 'off'
        if not value then table.insert(events,'off:'..last_line..'->'..node) end
    end
}
local actor = {State={onScreen=true,portrait={name='normal'}}}
characters = {LoadCharacterAsset=function() return 'load' end, Get=function() return actor end, Focus=function() end}
saydialogs = {think='think',character='character'}
sayoptions = {}
luamanager = {GetStoryText=function(key) return key end, ChangeScene=function() table.insert(events,'end:'..visible) end}
function mod_set_mood() end
function mod_hide_all() end
function mod_stop_voice() end
function mod_hide_mood() end
function mod_trace_node(id) node=id end
function mod_dialogue_timing() end
function setsaydialog() end
function setcharacter() end
function runwait(name) record(name); coroutine.yield() end
function wait() record('wait'); coroutine.yield() end
function say() record('say'); last_line=node; coroutine.yield() end
");
        var routine = script.CreateCoroutine(script.LoadString(lua));
        for (int frame = 0; frame < 50 && routine.Coroutine.State != CoroutineState.Dead; frame++)
            routine.Coroutine.Resume();
        if (routine.Coroutine.State != CoroutineState.Dead)
            throw new Exception("Think-mask fixture did not finish");
        var actual = script.Globals.Get("events").Table.Values.Select(value => value.String);
        if (!actual.SequenceEqual(expected))
            throw new Exception("Think mask changed during a dialogue yield or failed to clear: " + string.Join(" | ", actual));
    }
}
