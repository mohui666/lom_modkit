using System;
using System.Collections.Generic;
using System.Globalization;
using MoonSharp.Interpreter;
using Mortal.Core;
using Mortal.Story;
using OBB.Framework.Utils;

namespace MortalModHost
{
    // References here live only between node callbacks of one F5 request. The
    // writer never loads a save, performs a save or changes the active slot.
    internal sealed class DevDebugValues
    {
        private readonly ModPackage _package;
        private readonly string _slot;
        private readonly Dictionary<string,string> _original = new Dictionary<string,string>(StringComparer.Ordinal);
        private readonly Dictionary<string,(string Kind,string Key)> _keys =
            new Dictionary<string,(string,string)>(StringComparer.Ordinal);
        private readonly Dictionary<string,FlagData> _gameFlags = new Dictionary<string,FlagData>(StringComparer.Ordinal);
        private Script _script;
        private ScenarioEngine _scenario;

        internal DevDebugValues(ModPackage package, Script script)
        {
            _package = package;
            _slot = SaveSystem.Instance?.CurrentSlot;
            Bind(script);
        }

        internal void Bind(Script script)
        {
            if (script == null || !OwnsSlot() || !RuntimeTrace.Active ||
                !ReferenceEquals(ModOverlay.CurrentPackage,_package))
                throw new InvalidOperationException("当前剧情不属于本次 F5 调试");
            _script = script;
            _scenario = null;
        }

        internal bool OwnsSlot() => _slot == SaveSystem.Instance?.CurrentSlot
            && ModPlayModeSession.OwnsPreviewSlot(_package,_slot);

        internal void Detach() { _script = null; _scenario = null; }

        private (string Kind,string Key) Key(string watch)
        {
            if (!_keys.TryGetValue(watch,out var key))
                _keys[watch] = key = DevDebugPlan.ParseKey(watch);
            return key;
        }

        private static string Str(int n) => n.ToString(CultureInfo.InvariantCulture);
        private GameStat Stat(string id)
        {
            if (!EnumUtils.TryParseByStringValue(id,out GameStatType type))
                throw new ArgumentException("找不到玩家属性：" + id);
            return PlayerStatManagerData.Instance?.Stats.Get(type)
                ?? throw new ArgumentException("属性尚未就绪：" + id);
        }
        private int Count(string id)
        {
            int i = id.IndexOf(':');
            string category = id.Substring(0,i);
            string item = CustomGameplayRuntime.ResolveItemId(_package,category,id.Substring(i+1));
            ItemData entry = ItemDatabase.Instance?.GetItem(CustomGameplayRuntime.ItemType(category),item) as ItemData;
            if (entry == null) throw new ArgumentException("找不到物品：" + id);
            return entry.CurrentCount;
        }
        private ScenarioState Scenario()
        {
            if (_package.Scenario == null) throw new InvalidOperationException("未载入事件配置，请用事件测试");
            if (_scenario == null) _scenario = ScenarioRuntime.Open(_package);
            return _scenario.State;
        }
        private FlagData Flag(string key)
        {
            if (!_gameFlags.TryGetValue(key,out var flag))
                _gameFlags[key] = flag = MissionManagerData.Instance?.GetFlag(key);
            if (flag == null) throw new ArgumentException("找不到原版数值旗标：" + key);
            return flag;
        }
        private Table TableFor(string kind,bool create)
        {
            string name = kind == "flag" ? "modflags" : "modvars";
            var data = _script.Globals.Get(name);
            if (data.Type == DataType.Table) return data.Table;
            if (data.Type != DataType.Nil && data.Type != DataType.Void)
                throw new InvalidOperationException(name + " 不是状态表");
            if (!create) return null;
            var table = new Table(_script);
            _script.Globals.Set(name,DynValue.NewTable(table));
            return table;
        }

        // Record the underlying base value for restoration, but show and compare
        // the same final stat (with bonuses) as LuaManager.GetStatData(...,1).
        internal string Read(string watch)
        {
            var (kind,key) = Key(watch);
            string current;
            string restore = null;
            switch (kind)
            {
                case "flag":
                case "custom_flag":
                    var scalar = TableFor(kind,false)?.Get(key);
                    if (scalar == null || scalar.Type == DataType.Nil || scalar.Type == DataType.Void)
                    {
                        current = "0";
                        restore = ""; // preserve absence (nil differs from false in Lua)
                    }
                    else if (kind == "flag" && scalar.Type == DataType.Boolean)
                        current = scalar.Boolean ? "1" : "0";
                    else if (kind == "custom_flag" && scalar.Type == DataType.Number && scalar.Number % 1 == 0
                        && scalar.Number <= int.MaxValue && scalar.Number >= int.MinValue)
                        current = Str((int)scalar.Number);
                    else throw new InvalidOperationException("该字段不是可观察的标量：" + key);
                    break;
                case "game_flag": current = Str(Flag(key).State); break;
                case "date":
                    var date = PlayerStatManagerData.Instance?.GameTime
                        ?? throw new InvalidOperationException("日期尚未初始化");
                    current = Str(date.Year) + "-" + Str(date.Month) + "-" + Str((int)date.Stage);
                    break;
                case "stat":
                    var stat = Stat(key);
                    current = Str(stat.FinalValue);
                    restore = Str(stat.Value);
                    break;
                case "affinity": current = Str(GameplayChecks.AffinityValue(key,_package)); break;
                case "talent": current = Str(GameplayChecks.TalentLevel(key)); break;
                case "item": current = Str(Count(key)); break;
                case "persistent": current = Str(PersistentModState.Get(_package,key)); break;
                case "quest": current = ModQuestSession.Read(_package,key); break;
                case "event_task":
                    if (!Scenario().Tasks.TryGetValue(key,out current))
                        throw new ArgumentException("事件任务不存在：" + key);
                    break;
                case "event_var":
                    if (!Scenario().Variables.TryGetValue(key,out var stored)) restore = "";
                    current = Str(stored);
                    break;
                default: throw new ArgumentException("不支持的监视类型");
            }
            if (kind != "talent" && kind != "date" && !_original.ContainsKey(watch))
                _original.Add(watch,restore ?? current);
            return current;
        }

        internal IEnumerable<string> Originals => _original.Keys;

        internal string Edit(string watch,string value,bool restoring)
        {
            Bind(_script);
            var (kind,key) = Key(watch);
            if (restoring) value = _original[watch];
            else DevDebugPlan.ValidateEdit(watch,value);
            // Capture the old value and prove the resource exists before a write.
            string before = Read(watch);
            if (kind != "stat" && before == value) return before;
            switch (kind)
            {
                case "flag":
                case "custom_flag":
                    TableFor(kind,true).Set(key,value.Length == 0 ? DynValue.Nil
                        : kind == "flag" ? DynValue.NewBoolean(DevDebugPlan.Number(value) == 1)
                        : DynValue.NewNumber(DevDebugPlan.Number(value)));
                    LuaManagerPatch.CaptureTraceState(_script);
                    break;
                case "stat": case "affinity": case "game_flag":
                    int n = DevDebugPlan.Number(value);
                    if (kind == "affinity" && CustomAffinityRuntime.UsesSidecar(key))
                        CustomAffinityRuntime.Change(_package,key,n,true,false);
                    else
                    {
                        var modifier = UnityEngine.Object.FindObjectOfType<StatModifyManager>();
                        if (modifier == null) throw new InvalidOperationException("剧情数值修改器未就绪");
                        if (kind == "game_flag") modifier.SetFlag(key,n);
                        else if (kind == "stat") modifier.SetPlayer(key,n);
                        else modifier.SetCharacter(key,n);
                    }
                    break;
                case "item":
                    int i = key.IndexOf(':');
                    int delta = checked(DevDebugPlan.Number(value) - DevDebugPlan.Number(before));
                    CustomGameplayRuntime.ChangeItem(_package,key.Substring(0,i),key.Substring(i+1),delta);
                    break;
                case "persistent": PersistentModState.Set(_package,key,DevDebugPlan.Number(value)); break;
                case "quest": ModQuestSession.SetForPreview(_package,_slot,key,value); break;
                case "event_task": case "event_var":
                    ScenarioRuntime.SetForPreview(_package,kind,key,value);
                    _scenario = null;
                    break;
                default: throw new ArgumentException("此类型仅供观察");
            }
            return Read(watch);
        }
    }
}
