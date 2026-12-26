using System;
using System.Collections.Generic;
using System.Globalization;

namespace MortalModHost
{
    // Data-only debugger protocol. No expressions, reflection, file names or host
    // commands are accepted from the MOD: plans belong to a single F5 request.
    internal sealed class DevDebugPlan
    {
        internal const int MaxWatches = 32, MaxStops = 512;
        internal sealed class Stop
        {
            internal string Watch, Operator, Expected;
            internal int Hit;
            internal bool Matches(int occurrence, IDictionary<string,string> snapshot)
            {
                if (Hit != 0 && Hit != occurrence) return false;
                if (string.IsNullOrEmpty(Watch)) return true;
                if (!snapshot.TryGetValue(Watch,out string current)) return false;
                if (Operator == "==") return current == Expected;
                if (Operator == "!=") return current != Expected;
                if (!TryNumber(current,out int a) || !TryNumber(Expected,out int b)) return false;
                switch (Operator)
                {
                    case ">": return a > b;
                    case "<": return a < b;
                    case ">=": return a >= b;
                    case "<=": return a <= b;
                    default: return false;
                }
            }
        }
        internal readonly Dictionary<(string,string),Stop> Stops = new Dictionary<(string,string),Stop>();
        internal readonly List<string> Watches = new List<string>();
        internal readonly Dictionary<string,string> Initial = new Dictionary<string,string>(StringComparer.Ordinal);
        internal (string Story,string Node) Until;
        internal bool RunningToTarget => Until.Story != null;
        internal bool IsTarget(string script, string node) => RunningToTarget && Until == (script,node);

        internal static bool ValidToken(string s)
        {
            if (s == null || s.Length != 32) return false;
            foreach (char c in s) if (!(c >= 'a' && c <= 'f' || c >= '0' && c <= '9')) return false;
            return true;
        }

        internal static void ValidateEnvelope(Dictionary<string,object> root,string request)
        {
            ScenarioJson.Int(root,"format",1,1);
            if (!ValidToken(request) || ScenarioJson.Text(root,"request_id") != request)
                throw new FormatException("调试请求已过期");
        }

        private static bool TryNumber(string value,out int n)
        {
            return int.TryParse(value,NumberStyles.AllowLeadingSign,CultureInfo.InvariantCulture,out n);
        }

        internal static int Number(string value)
        {
            if (!TryNumber(value,out int n)) throw new FormatException("需要 32 位整数");
            return n;
        }

        private static string Nonempty(string s,int limit)
        {
            if (string.IsNullOrWhiteSpace(s) || s.Length > limit)
                throw new FormatException("编号或值为空或过长");
            foreach (char c in s) if (char.IsControl(c)) throw new FormatException("调试字段不能包含控制字符");
            return s;
        }

        internal static (string,string) Location(Dictionary<string,object> row)
        {
            return (Nonempty(ScenarioJson.Text(row,"script"),256),Nonempty(ScenarioJson.Text(row,"node"),256));
        }

        internal static (string Kind,string Key) ParseKey(string watch)
        {
            Nonempty(watch,192);
            int delimiter = watch.IndexOf(':');
            if (delimiter <= 0) throw new FormatException("请按 类别:编号 填写监视项");
            string kind = watch.Substring(0,delimiter), key = Nonempty(watch.Substring(delimiter+1),190);
            switch (kind)
            {
                case "item":
                    int p = key.IndexOf(':');
                    if (p <= 0 || p+1 == key.Length ||
                        !(key.StartsWith("book:",StringComparison.Ordinal)
                        || key.StartsWith("misc:",StringComparison.Ordinal)
                        || key.StartsWith("special:",StringComparison.Ordinal)
                        || key.StartsWith("consumable:",StringComparison.Ordinal)))
                        throw new FormatException("物品需要类别和编号，例如 item:misc:3001");
                    break;
                case "quest":
                case "event_task":
                case "event_var":
                    if (!ScenarioJson.ValidId(key)) throw new FormatException("任务或事件变量编号无效");
                    break;
                case "date":
                    if (key != "current") throw new FormatException("日期键应为 date:current");
                    break;
                case "stat": case "affinity": case "custom_flag": case "flag":
                case "persistent": case "game_flag": case "talent": break;
                default: throw new FormatException("未知监视类型");
            }
            return (kind,key);
        }

        internal static void ValidateEdit(string watch,string value)
        {
            var parts = ParseKey(watch);
            Nonempty(value,128);
            switch (parts.Kind)
            {
                case "date": case "talent": throw new FormatException("日期和天赋只读");
                case "quest":
                    if (value != "inactive" && value != "active" && value != "completed" && value != "failed")
                        throw new FormatException("任务状态应为 inactive、active、completed 或 failed");
                    return;
                case "event_task":
                    if (!ScenarioJson.ValidId(value)) throw new FormatException("事件任务状态编号无效");
                    return;
            }
            int n = Number(value);
            if (parts.Kind == "flag" && n != 0 && n != 1) throw new FormatException("布尔旗标只接受 0 或 1");
            if (parts.Kind == "affinity" && (n < 0 || n > 100)) throw new FormatException("好感点数为 0～100");
            if (parts.Kind == "item" && n < 0) throw new FormatException("物品数量不能为负数");
        }

        private void Watch(string key)
        {
            ParseKey(key);
            if (Watches.Contains(key)) return;
            if (Watches.Count >= MaxWatches) throw new FormatException("每次最多监视 32 项（含条件和预设）");
            Watches.Add(key);
        }

        private static string Condition(Stop stop)
        {
            string kind = ParseKey(stop.Watch).Kind;
            if (kind == "quest" || kind == "event_task" || kind == "date")
            {
                if (stop.Operator != "==" && stop.Operator != "!=")
                    throw new FormatException("日期和任务状态只接受 == 或 !=");
                if (kind != "date")
                {
                    ValidateEdit(stop.Watch,stop.Expected);
                    return stop.Expected;
                }
                string[] parts = stop.Expected.Split('-');
                if (parts.Length != 3 || !TryNumber(parts[0],out var year) || year < 0 ||
                    !TryNumber(parts[1],out var month) || month < 1 || month > 12 ||
                    !TryNumber(parts[2],out var stage) || stage < 1 || stage > 3)
                    throw new FormatException("请填写年-月-旬，例如 2-3-1");
                return string.Format(CultureInfo.InvariantCulture,"{0}-{1}-{2}",year,month,stage);
            }
            switch (stop.Operator)
            {
                case "==": case "!=": case ">": case "<": case ">=": case "<=":
                    return Number(stop.Expected).ToString(CultureInfo.InvariantCulture);
                default: throw new FormatException("未知断点比较方式");
            }
        }

        internal static DevDebugPlan Parse(Dictionary<string,object> root,string request)
        {
            ValidateEnvelope(root,request);
            ScenarioJson.Fields(root,"format","request_id","stops","watch","initial","until");
            var plan = new DevDebugPlan();
            foreach (object watch in ScenarioJson.Array(root,"watch",true))
                plan.Watch(watch as string);
            if (root.TryGetValue("until",out object target) && target != null)
            {
                var at = ScenarioJson.Object(target);
                ScenarioJson.Fields(at,"script","node");
                plan.Until = Location(at);
            }
            if (root.TryGetValue("initial",out object initial))
            {
                foreach (var pair in ScenarioJson.Object(initial))
                {
                    string value = pair.Value as string;
                    ValidateEdit(pair.Key,value);
                    plan.Watch(pair.Key);
                    plan.Initial.Add(pair.Key,value);
                }
            }
            foreach (object raw in ScenarioJson.Array(root,"stops",true))
            {
                var row = ScenarioJson.Object(raw);
                ScenarioJson.Fields(row,"script","node","hit","key","op","value");
                if (plan.Stops.Count >= MaxStops) throw new FormatException("断点最多 512 个");
                var stop = new Stop { Hit = ScenarioJson.Int(row,"hit",0,50000,0), Watch = ScenarioJson.Text(row,"key",false) };
                if (!string.IsNullOrEmpty(stop.Watch))
                {
                    plan.Watch(stop.Watch);
                    stop.Operator = ScenarioJson.Text(row,"op");
                    stop.Expected = Nonempty(ScenarioJson.Text(row,"value"),128);
                    stop.Expected = Condition(stop);
                }
                plan.Stops.Add(Location(row),stop);
            }
            return plan;
        }

        // A command acts only on the current visit. A replay, loop, scene switch
        // or fresh F5 request must never inherit edits meant for the old pause.
        internal static string ValidateCommand(Dictionary<string,object> root,string request,int visit,bool paused)
        {
            ValidateEnvelope(root,request);
            if (!ValidToken(ScenarioJson.Text(root,"nonce"))) throw new FormatException("缺少命令编号");
            string action = ScenarioJson.Text(root,"cmd");
            switch (action)
            {
                case "pause": case "cancel":
                    ScenarioJson.Fields(root,"format","request_id","nonce","cmd","visit");
                    return action;
                case "continue": case "step": case "restore":
                    ScenarioJson.Fields(root,"format","request_id","nonce","cmd","visit");
                    break;
                case "set":
                    ScenarioJson.Fields(root,"format","request_id","nonce","cmd","visit","key","value");
                    ValidateEdit(ScenarioJson.Text(root,"key"),ScenarioJson.Text(root,"value"));
                    break;
                default: throw new FormatException("未知调试命令");
            }
            if (!paused || visit <= 0 || ScenarioJson.Int(root,"visit",1,int.MaxValue) != visit)
                throw new InvalidOperationException("已离开该断点，等待下一次暂停");
            return action;
        }
    }
}
