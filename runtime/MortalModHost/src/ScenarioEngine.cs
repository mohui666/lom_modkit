using System;
using System.Collections;
using System.Collections.Generic;
using System.Globalization;
using System.Text;

namespace MortalModHost
{
    internal interface IScenarioContext
    {
        int Year { get; }
        int Month { get; }
        int Stage { get; }
        int Action { get; }
        object Read(string source, string key);
    }
    internal sealed class ScenarioState
    {
        internal readonly Dictionary<string, int> Variables = new Dictionary<string, int>(StringComparer.Ordinal);
        internal readonly Dictionary<string, string> Tasks = new Dictionary<string, string>(StringComparer.Ordinal);
        internal readonly Dictionary<string, string> Attempts = new Dictionary<string, string>(StringComparer.Ordinal);
        internal readonly Dictionary<string, string> Pools = new Dictionary<string, string>(StringComparer.Ordinal);
        internal readonly HashSet<string> Completed = new HashSet<string>(StringComparer.Ordinal);
        internal string Pending;
        internal string Result = "completed";
        internal StoryEntryReturn StoryReturn;

        internal static ScenarioState Parse(string json)
        {
            var r = ScenarioJson.Object(MiniJson.Parse(json));
            ScenarioJson.Fields(r, "schema", "variables", "tasks", "attempts", "pools", "completed", "pending", "result", "story_return");
            ScenarioJson.Int(r,"schema",1,1);
            var state = new ScenarioState();
            var vars = ScenarioJson.Object(ScenarioJson.Value(r,"variables"));
            ScenarioJson.Require(vars.Count <= 256,"存档变量过多");
            foreach (var v in vars) { ScenarioJson.Require(ScenarioJson.ValidId(v.Key),"存档变量键无效"); state.Variables.Add(v.Key,ScenarioJson.Int(vars,v.Key,int.MinValue,int.MaxValue)); }
            foreach (string key in new[] { "tasks", "attempts", "pools" })
            {
                if(key=="pools" && !r.ContainsKey(key))continue;
                var values = ScenarioJson.Object(ScenarioJson.Value(r,key));
                ScenarioJson.Require(values.Count <= 4096,"存档状态过多");
                foreach (var v in values)
                {
                    ScenarioJson.Require(ScenarioJson.ValidId(v.Key) && v.Value is string && ((string)v.Value).Length <= 128,"存档状态无效");
                    (key == "tasks" ? state.Tasks : key=="pools" ? state.Pools : state.Attempts).Add(v.Key,(string)v.Value);
                }
            }
            var completed = ScenarioJson.Array(r,"completed");
            ScenarioJson.Require(completed.Count <= 4096,"存档完成记录过多");
            foreach (object v in completed) { ScenarioJson.Require(ScenarioJson.ValidId(v as string),"完成记录无效"); state.Completed.Add((string)v); }
            state.Pending=ScenarioJson.Text(r,"pending",false);
            ScenarioJson.Require(state.Pending == null || ScenarioJson.ValidId(state.Pending),"存档事件 id 无效");
            state.Result=ScenarioJson.Id(r,"result");
            object storyReturn;
            if (r.TryGetValue("story_return",out storyReturn)) {
                ScenarioJson.Require(state.Pending!=null,"章节续接缺少进行中事件");
                state.StoryReturn=StoryEntryReturn.Parse(ScenarioJson.Object(storyReturn));
            }
            return state;
        }
        internal static string ToJson(object value) { return WriteJson(value,true); }
        internal static void AppendJson(StringBuilder target,object value)
        {
            char[] scratch = null;
            Write(target,value,ref scratch,true);
        }
        internal static string ToJsonManaged(object value) { return WriteJson(value,false); }
        private static string WriteJson(object value,bool native) {var b=new StringBuilder();char[] scratch=null;Write(b,value,ref scratch,native);return b.ToString();}
        internal string Serialize()
        {
            var completed = new List<string>(Completed); completed.Sort(StringComparer.Ordinal);
            var r = new Dictionary<string,object> {
                {"schema",1},{"variables",Variables},{"tasks",Tasks},{"attempts",Attempts},{"pools",Pools},
                {"completed",completed},{"result",Result}
            };
            if (Pending != null) r.Add("pending",Pending);
            if (StoryReturn != null) r.Add("story_return",StoryReturn.ToJson());
            return WriteJson(r,true);
        }
        private static void Write(StringBuilder b, object value, ref char[] scratch, bool native)
        {
            if (value == null) { b.Append("null"); return; }
            string text = value as string;
            if (text != null)
            {
                if (native && NativeJsonWrite.TryAppend(b,text,ref scratch)) return;
                b.Append('"');
                foreach (char c in text)
                {
                    if (c == '"' || c == '\\') b.Append('\\').Append(c);
                    else if (c < 32) b.Append("\\u").Append(((int)c).ToString("x4",CultureInfo.InvariantCulture));
                    else b.Append(c);
                }
                b.Append('"'); return;
            }
            var d = value as IDictionary;
            if (d != null)
            {
                var keys = new List<string>(); foreach (object key in d.Keys) keys.Add((string)key); keys.Sort(StringComparer.Ordinal);
                b.Append('{'); bool first=true;
                foreach (string key in keys) { if (!first) b.Append(','); first=false; Write(b,key,ref scratch,native); b.Append(':'); Write(b,d[key],ref scratch,native); }
                b.Append('}'); return;
            }
            var a = value as IEnumerable;
            if (a != null)
            {
                b.Append('['); bool first=true;
                foreach (object v in a) { if (!first) b.Append(','); first=false; Write(b,v,ref scratch,native); } b.Append(']'); return;
            }
            if (value is bool) b.Append((bool)value ? "true" : "false");
            else b.Append(Convert.ToString(value,CultureInfo.InvariantCulture));
        }
    }
    // Stored inside the existing namespaced event record, alongside Pending.
    // These are the original LuaManager script registers, not a second save file.
    internal sealed class StoryEntryReturn
    {
        internal string Target, From, Start="", Travel="", Temp1="", Temp2="", Temp3="";
        internal bool SaveEnabled;
        internal static StoryEntryReturn Parse(Dictionary<string,object> value)
        {
            ScenarioJson.Fields(value,"target","from","start","save_enabled","travel","temp1","temp2","temp3");
            var result=new StoryEntryReturn {Target=ScenarioJson.Text(value,"target"),From=ScenarioJson.Text(value,"from",false),
                Start=ScenarioJson.Text(value,"start"),SaveEnabled=ScenarioJson.Bool(value,"save_enabled",false),
                Travel=ScenarioJson.Text(value,"travel"),Temp1=ScenarioJson.Text(value,"temp1"),
                Temp2=ScenarioJson.Text(value,"temp2"),Temp3=ScenarioJson.Text(value,"temp3")};
            ScenarioJson.Require(VanillaStoryPatch.ValidTarget(result.Target),"章节续接目标无效");
            foreach(string script in new[]{result.From,result.Start,result.Travel,result.Temp1,result.Temp2,result.Temp3})
                ScenarioJson.Require(script==null || script.Length<=256,"章节续接寄存器过长");
            return result;
        }
        internal Dictionary<string,object> ToJson()
        {
            var value=new Dictionary<string,object>{{"target",Target},{"start",Start},{"save_enabled",SaveEnabled},
                {"travel",Travel},{"temp1",Temp1},{"temp2",Temp2},{"temp3",Temp3}};
            if(From!=null)value.Add("from",From);
            return value;
        }
    }
    internal sealed class ScenarioEngine
    {
        internal readonly ScenarioConfig Config;
        internal readonly ScenarioState State;
        private readonly IScenarioContext _context;
        private readonly Func<double> _random;
        // Only the selected event in a tracked, isolated request is observed.
        // Recording consumes values already read by the scheduler. Never roll or read twice.
        internal string ObserveId;
        internal List<Dictionary<string,object>> Checks;
        private bool _checking;
        private void Check(string source, string key, object target, object actual, bool? pass, string op="eq")
        {
            if (Checks == null || Checks.Count >= 512) return;
            Checks.Add(new Dictionary<string,object> {
                {"source",source},{"key",key},{"op",op},{"value",target},{"actual",actual},{"pass",pass}
            });
        }
        internal ScenarioEngine(ScenarioConfig config, ScenarioState state, IScenarioContext context, Func<double> random)
        {
            Config=config; State=state; _context=context; _random=random;
            foreach (ScenarioTask task in config.Tasks.Values)
            {
                string current;
                if (!state.Tasks.TryGetValue(task.Id,out current)) state.Tasks[task.Id]=task.Initial;
                else if (!task.States.Contains(current)) throw new InvalidOperationException("任务存档状态不在当前配置中："+task.Id+"/"+current);
            }
            if (state.Pending != null && config.FindEvent(state.Pending) == null) throw new InvalidOperationException("存档中的进行中事件已不在配置中："+state.Pending);
            if (state.Pending!=null && config.FindEvent(state.Pending).Trigger=="story_entry")
                ScenarioJson.Require(state.StoryReturn!=null,"进行中的章节入口事件缺少续接数据");
            if (state.StoryReturn!=null) {
                var pending=config.FindEvent(state.Pending);
                ScenarioJson.Require(pending!=null && pending.Trigger=="story_entry" && pending.Target==state.StoryReturn.Target
                    && (pending.From==null || pending.From==state.StoryReturn.From),"存档中的章节续接与当前事件配置不一致");
            }
        }
        internal static bool ModeAllows(string mode, string packageCampaign, string activeCampaign)
        {
            return mode == "addon" ? string.IsNullOrEmpty(activeCampaign) : !string.IsNullOrEmpty(activeCampaign) && string.Equals(packageCampaign,activeCampaign,StringComparison.Ordinal);
        }
        internal ScenarioEvent BeginEntry()
        {
            if (State.Pending != null) throw new InvalidOperationException("已有进行中的事件");
            ScenarioEvent e=Config.FindEvent(Config.EntryEvent);
            if (e == null || e.Trigger != "start" || !e.Enabled) throw new InvalidOperationException("开场事件不可用");
            State.Pending=e.Id; State.Result="completed"; return e;
        }
        internal ScenarioEvent Select(string trigger, string position)
        {
            return Select(trigger,position,null,null);
        }
        internal ScenarioEvent Select(string trigger, string position, string target, string from)
        { return SelectCore(trigger,position,target,from,true); }
        internal ScenarioEvent SelectManaged(string trigger,string position,string target,string from)
        { return SelectCore(trigger,position,target,from,false); }
        private ScenarioEvent SelectCore(string trigger, string position, string target, string from,bool native)
        {
            Checks=null;
            if (State.Pending != null) return null;
            // Old auto/position-only packages must not advance task transitions
            // merely because the game enters an original chapter.
            if (trigger=="story_entry" && !Config.MatchesStoryEntry(target,from)) return null;
            var transitions=new Dictionary<string,string>(StringComparer.Ordinal);
            foreach (ScenarioTask task in Config.Tasks.Values)
            {
                foreach (object raw in ScenarioJson.Array(task.Raw,"transitions",true))
                {
                    var r=ScenarioJson.Object(raw);
                    if (State.Tasks[task.Id]==ScenarioJson.Text(r,"from") && Test(ScenarioJson.Value(r,"when")))
                    { transitions[task.Id]=ScenarioJson.Text(r,"to"); break; }
                }
            }
            foreach (var change in transitions) State.Tasks[change.Key]=change.Value;
            var periodTokens = new PeriodTokens();
            var candidates=new List<ScenarioEvent>();
            var declarations = native && Config.Events.Count >= 32 && NativeScenarioPlan.IsAvailable ? new List<int>() : null;
            int declaration=-1;
            foreach (ScenarioEvent e in Config.Events)
            {
                declaration++;
                string attempt;
                if (e.Trigger != trigger || (trigger=="position" && e.Position!=position)
                    || trigger=="story_entry" && (e.Target!=target || e.From!=null && e.From!=from)) continue;
                bool track=ObserveId!=null && e.Id==ObserveId;
                if (track) {
                    Checks=new List<Dictionary<string,object>>();
                    Check("enabled",e.Id,true,e.Enabled,e.Enabled);
                }
                if (!e.Enabled) continue;
                if (e.Once && State.Completed.Contains(e.Id)) {
                    if(track)Check("once",e.Id,false,true,false);
                    continue;
                }
                if (e.Pool!=null && State.Pools.TryGetValue(e.Pool,out attempt) && attempt==Token(e.Check,ref periodTokens,native)
                    || State.Attempts.TryGetValue(e.Id,out attempt) && attempt==Token(e.Check,ref periodTokens,native)) {
                    if(track)Check("period",e.Check,"unused",attempt,false);
                    continue;
                }
                if(track)Check("period",e.Check,"unused","unused",true);
                _checking=track;
                bool eligible;
                try { eligible=Test(e.When); }
                finally { _checking=false; }
                if (track) Check("conditions",e.Id,true,eligible,eligible);
                if(!eligible) continue;
                candidates.Add(e);
                if(declarations!=null)declarations.Add(declaration);
            }
            // List.Sort is not stable; preserve declaration order explicitly for equal priorities.
            NativeScenarioPlan plan = native && candidates.Count >= 32 && NativeScenarioPlan.IsAvailable
                ? NativeScenarioPlan.Build(candidates,declarations) : null;
            if(plan==null)candidates.Sort((a,b) => a.Priority != b.Priority ? b.Priority.CompareTo(a.Priority) : Config.Events.IndexOf(a).CompareTo(Config.Events.IndexOf(b)));
            var processed=new HashSet<string>(StringComparer.Ordinal);
            for(int firstIndex=0;firstIndex<candidates.Count;firstIndex++)
            {
                int candidateIndex=plan==null?firstIndex:plan.Order[firstIndex];
                ScenarioEvent first=candidates[candidateIndex];
                if (!processed.Add(first.Id)) continue;
                List<ScenarioEvent> group=null;
                int begin=0,groupCount=0;
                if(plan!=null){
                    begin=plan.Offsets[candidateIndex];groupCount=plan.Counts[candidateIndex];
                    for(int member=begin;member<begin+groupCount;member++)processed.Add(candidates[plan.Members[member]].Id);
                } else {
                    group=new List<ScenarioEvent>();
                    foreach (ScenarioEvent e in candidates)
                        if (ReferenceEquals(e,first) || first.Pool!=null && first.Pool==e.Pool) { group.Add(e); processed.Add(e.Id); }
                    groupCount=group.Count;
                }
                var ready=new List<ScenarioEvent>(); var weights=new List<long>(); long total=0;
                if(first.Pool!=null)State.Pools[first.Pool]=Token(first.Check,ref periodTokens,native);
                for(int member=0;member<groupCount;member++)
                {
                    ScenarioEvent e=plan==null?group[member]:candidates[plan.Members[begin+member]];
                    State.Attempts[e.Id]=Token(e.Check,ref periodTokens,native);
                    // A failed chance draw consumes this period, so reopening a scene cannot reroll it.
                    double? sampled=e.Chance>0 && e.Chance<100 ? Draw()*100 : (double?)null;
                    bool passed=e.Chance>0 && (!sampled.HasValue || sampled.Value<e.Chance);
                    if(e.Id==ObserveId)Check("chance","%",e.Chance,sampled,passed,"lt");
                    if (!passed) continue;
                    long weight=e.Weight;
                    foreach (object raw in ScenarioJson.Array(e.Raw,"weight_modifiers",true))
                    {
                        var r=ScenarioJson.Object(raw);
                        if (Test(ScenarioJson.Value(r,"when"))) weight+=ScenarioJson.Int(r,"add",-100000,100000);
                    }
                    weight=Math.Max(0,weight);
                    if(e.Id==ObserveId)Check("weight",e.Id,0,weight,weight>0,"gt");
                    if (weight==0) continue;
                    ready.Add(e); weights.Add(weight); total+=weight;
                }
                if (ready.Count==0) continue;
                int index=0;
                if (first.Pool!=null && ready.Count>1)
                {
                    double roll=Draw()*total;
                    while (index<ready.Count-1 && roll>=weights[index]) { roll-=weights[index]; index++; }
                }
                ScenarioEvent selected=ready[index]; State.Pending=selected.Id; State.Result="completed";
                if (Checks!=null) {
                    ScenarioEvent watched=Config.FindEvent(ObserveId);
                    if (watched!=null) {
                        Check("priority",selected.Id,watched.Priority,selected.Priority,null);
                        Check("selected",selected.Id,ObserveId,selected.Id,selected.Id==ObserveId);
                    }
                }
                if(trigger=="story_entry")State.StoryReturn=new StoryEntryReturn {Target=target,From=from};
                return selected;
            }
            return null;
        }
        internal void SetResult(string result)
        {
            var e=Config.FindEvent(State.Pending);
            if (e==null || !e.Outcomes.ContainsKey(result)) throw new InvalidOperationException("事件结果未在配置中定义："+result);
            State.Result=result;
        }
        internal void Complete(Action<List<object>> applyActions = null, Action<ScenarioState> validateState = null)
        {
            var e=Config.FindEvent(State.Pending);
            if (e==null) throw new InvalidOperationException("没有进行中的事件");
            object raw;
            if (!e.Outcomes.TryGetValue(State.Result,out raw)) throw new InvalidOperationException("当前结果不存在："+State.Result);
            var effects=ScenarioJson.Object(raw);
            var variables=new Dictionary<string,int>(State.Variables,StringComparer.Ordinal);
            object ops;
            if (effects.TryGetValue("variables",out ops))
            {
                foreach (var effect in ScenarioJson.Object(ops))
                {
                    var op=ScenarioJson.Object(effect.Value); int current; variables.TryGetValue(effect.Key,out current);
                    int value=ScenarioJson.Int(op,"value",int.MinValue,int.MaxValue);
                    variables[effect.Key]=ScenarioJson.Text(op,"op")=="set" ? value : checked(current+value);
                }
            }
            if (variables.Count>256) throw new InvalidOperationException("事件变量超过 256 项");
            var next=ScenarioState.Parse(State.Serialize());
            next.Variables.Clear(); foreach (var v in variables) next.Variables.Add(v.Key,v.Value);
            if (effects.TryGetValue("tasks",out ops)) foreach (var t in ScenarioJson.Object(ops)) next.Tasks[t.Key]=(string)t.Value;
            next.Completed.Add(e.Id); next.Pending=null; next.Result="completed"; next.StoryReturn=null;
            if(validateState!=null) validateState(next);
            var actions=ScenarioJson.Array(effects,"actions",true);
            if(actions.Count>0) {
                if(applyActions==null) throw new InvalidOperationException("结果动作执行器未提供");
                applyActions(actions);
            }
            // Commit owned state only after preflight and official actions succeed.
            State.Variables.Clear(); foreach (var v in next.Variables) State.Variables.Add(v.Key,v.Value);
            State.Tasks.Clear(); foreach (var t in next.Tasks) State.Tasks.Add(t.Key,t.Value);
            State.Completed.Add(e.Id); State.Pending=null; State.Result="completed"; State.StoryReturn=null;
        }
        internal void Abort() { State.Pending=null; State.Result="completed"; State.StoryReturn=null; }
        private struct PeriodTokens
        {
            internal PeriodToken Month, Stage, Action;
        }
        private struct PeriodToken
        {
            private int _year, _month, _stage, _action;
            private string _text;
            internal string Format(int year,int month,int stage,int action,int components)
            {
                if(_text!=null && _year==year && _month==month && _stage==stage && _action==action) return _text;
                _year=year;_month=month;_stage=stage;_action=action;
                string token=year.ToString(CultureInfo.InvariantCulture)+"/"+month.ToString(CultureInfo.InvariantCulture);
                if(components>=3)token+="/"+stage.ToString(CultureInfo.InvariantCulture);
                if(components==4)token+="/"+action.ToString(CultureInfo.InvariantCulture);
                return _text=token;
            }
        }
        private string Token(string check,ref PeriodTokens tokens,bool reuse)
        {
            if(!reuse)return Token(check);
            // Read every property at the original call site and in the original
            // order. Reuse only the formatted immutable value within this Select;
            // Context may change between reads, callbacks or separate dispatches.
            int year=_context.Year,month=_context.Month;
            if(check=="month")return tokens.Month.Format(year,month,0,0,2);
            int stage=_context.Stage;
            if(check!="action")return tokens.Stage.Format(year,month,stage,0,3);
            return tokens.Action.Format(year,month,stage,_context.Action,4);
        }
        private string Token(string check)
        {
            string token=_context.Year.ToString(CultureInfo.InvariantCulture)+"/"+_context.Month.ToString(CultureInfo.InvariantCulture);
            if (check!="month") token+="/"+_context.Stage.ToString(CultureInfo.InvariantCulture);
            if (check=="action") token+="/"+_context.Action.ToString(CultureInfo.InvariantCulture);
            return token;
        }
        private double Draw() { double v=_random(); if (double.IsNaN(v) || v<0 || v>=1) throw new InvalidOperationException("随机源必须返回 [0,1)"); return v; }
        internal bool Test(object raw)
        {
            var c=ScenarioJson.Object(raw); object children;
            if (c.TryGetValue("all",out children)) { foreach (object child in (List<object>)children) if (!Test(child)) return false; return true; }
            if (c.TryGetValue("any",out children)) { foreach (object child in (List<object>)children) if (Test(child)) return true; return false; }
            if (c.TryGetValue("not",out children)) return !Test(children);
            string source=ScenarioJson.Text(c,"source"),key=ScenarioJson.Text(c,"key"),op=ScenarioJson.Text(c,"op");
            object actual;
            if (source=="variable") { int n; State.Variables.TryGetValue(key,out n); actual=n; }
            else if (source=="task") actual=State.Tasks[key];
            else if (source=="time") actual=key=="year" ? _context.Year : key=="month" ? _context.Month : key=="stage" ? _context.Stage : _context.Action;
            else actual=_context.Read(source,key);
            if (actual==null) throw new InvalidOperationException("条件值不可用："+source+"/"+key);
            object wanted=ScenarioJson.Value(c,"value");
            int comparison=actual is string ? string.CompareOrdinal((string)actual,(string)wanted) : Convert.ToInt64(actual,CultureInfo.InvariantCulture).CompareTo(Convert.ToInt64(wanted,CultureInfo.InvariantCulture));
            bool pass;
            switch (op) {
                case "eq": pass=comparison==0; break;
                case "ne": pass=comparison!=0; break;
                case "lt": pass=comparison<0; break;
                case "le": pass=comparison<=0; break;
                case "gt": pass=comparison>0; break;
                case "ge": pass=comparison>=0; break;
                default:throw new InvalidOperationException("比较无效");
            }
            if (_checking) Check(source,key,wanted,actual,pass,op);
            return pass;
        }
    }
}
