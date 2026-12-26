using System;
using System.Collections.Generic;
using System.IO;
using System.Text;
using System.Diagnostics;
using Row = System.Collections.Generic.Dictionary<string,object>;

namespace MortalModHost
{
    internal static class DevDebugTests
    {
        private const string Token = "bffd87a9a4f24223a176deab339ccb20";
        private const string Next = "0d185520f0d94378a34b5039fe074c29";
        private static void Check(bool ok,string message)
        {
            if (!ok) throw new InvalidOperationException(message);
        }
        private static void Reject(Action call)
        {
            try { call(); }
            catch (FormatException) { return; }
            catch (InvalidOperationException) { return; }
            catch (ArgumentException) { return; }
            throw new Exception("invalid debug input was accepted");
        }
        private static Row Json(string fragment)
        {
            return ScenarioJson.Object(MiniJson.Parse("{\"format\":1,\"request_id\":\""+Token+"\","+fragment+"}"));
        }

        private static string OriginalRow(string kind,int seq,Dictionary<string,string> watch)
        {
            var row = new Row{
                {"request_id",Token},{"seq",seq},{"kind",kind},{"script","main"},{"node","n\"\\\t分支"},
                {"occurrence",1},{"time_ms",1798249302015L}
            };
            if (kind=="choice") row["option"]=1;
            if (kind=="enter" && watch!=null) row["watch"]=watch;
            return ScenarioState.ToJson(row);
        }

        private static void TestWriter()
        {
            var output = new StringBuilder(32768);
            var route = new DevRoute();
            route.Enter("main","n\"\\\t分支","choice");
            foreach (var kind in new[] { "enter","choice","mark","stopped" })
            {
                var map = new Dictionary<string,string> {{"custom_flag:次数","-1"},{"flag:灯","1"}};
                output.Clear();
                route.Append(output,Token,1,kind,"main","n\"\\\t分支",1798249302015L,1,map);
                Check(output.ToString()==OriginalRow(kind,1,map)+Environment.NewLine,"route writer must retain escaped field order "+kind);
            }
            if (Environment.GetEnvironmentVariable("LOM_MEASURE_F5")!="1") return;
            const int count=50000;
            var buffer = new StringBuilder(32768);
            long Append(bool direct,int loops)
            {
                long total=0;
                buffer.Clear();
                for(int i=0;i<loops;i++)
                {
                    if (direct) route.Append(buffer,Token,i+1,"enter","main","n\"\\\t分支",1798249302015L,-1,null);
                    else buffer.AppendLine(OriginalRow("enter",i+1,null));
                    if(buffer.Length>=32000){total+=buffer.Length;buffer.Clear();}
                }
                return total+buffer.Length;
            }
            Check(Append(false,1000)==Append(true,1000),"route writer equality warmup");
            foreach(bool direct in new[]{false,true})
            {
                var results=new List<double>();
                long bytes=0,total=0;
                for(int n=0;n<5;n++)
                {
                    var watch=Stopwatch.StartNew();
                    long start=GC.GetAllocatedBytesForCurrentThread();
                    total=Append(direct,count);
                    bytes=GC.GetAllocatedBytesForCurrentThread()-start;
                    watch.Stop();
                    results.Add(watch.Elapsed.TotalMilliseconds);
                }
                results.Sort();
                Console.WriteLine($"F5 route {count} entries, direct={direct}, median={results[2]:F2}ms, allocated={bytes}, characters={total}");
            }
        }

        internal static void Run(string root)
        {
            TestWriter();
            var route = new DevRoute();
            object lhs = new object(), rhs = new object();
            route.Enter("main","same_target","choice");
            route.Register(lhs); route.Register(lhs); route.Register(rhs);
            Check(route.Select(new object()) == -1 && route.Select(rhs) == 1 && route.Select(rhs) == -1,
                "disabled first slot, duplicate base callback and shared destination");
            route.Enter("main","same_target","choice");
            Check(route.Occurrence == 2 && route.Select(rhs) == -1,"a loop must reset its callbacks");
            route.Register(lhs);
            Check(route.Select(lhs) == 0,"the same option may be visited repeatedly");
            route.Enter("other","same_target","say");
            route.Register(rhs);
            Check(route.Occurrence == 1 && route.Select(rhs) == -1,"story boundary and non-menu input");

            var src = Json(@"""stops"":[{""script"":""main"",""node"":""door"",""key"":""custom_flag:钥匙"",""hit"":2,""op"":"">="",""value"":""5""}],
                ""watch"":[""item:special:user:fan""],""initial"":{""quest:join"":""active""},
                ""until"":{""script"":""main"",""node"":""exit""}");
            var plan = DevDebugPlan.Parse(src,Token);
            var stop = plan.Stops[("main","door")];
            var values = new Dictionary<string,string>{{"custom_flag:钥匙","5"}};
            Check(!stop.Matches(1,values) && stop.Matches(2,values) && !stop.Matches(3,values),
                "conditional Nth-hit breakpoint");
            values["custom_flag:钥匙"] = "4";
            Check(!stop.Matches(2,values) && plan.Watches.Count == 3,"watch promotion");
            stop.Operator = "!=";
            values.Clear();
            Check(!stop.Matches(2,values) && plan.IsTarget("main","exit") && !plan.IsTarget("other","exit"),
                "missing watch cannot satisfy an inequality");
            Reject(() => DevDebugPlan.Parse(src,Next));
            Reject(() => DevDebugPlan.Parse(Json(@"""watch"":[""custom_flag:""]"),Token));
            Reject(() => DevDebugPlan.Parse(Json(@"""watch"":[""lua:execute""]"),Token));
            Reject(() => DevDebugPlan.Parse(Json(@"""initial"":{""quest:test"":""invalid""}"),Token));
            Reject(() => DevDebugPlan.Parse(Json(@"""initial"":{""talent:A"":""1""}"),Token));
            Check(DevDebugPlan.Parse(Json(@"""watch"":[""date:current""]"),Token).Watches.Count==1,"read-only date");
            DevDebugPlan.Stop Predicate(string key,string op,string value)
            {
                var input = Json(@"""stops"":[]");
                var row = new Row {{"script","main"},{"node","a"},{"key",key},{"op",op},{"value",value}};
                ((List<object>)input["stops"]).Add(row);
                return DevDebugPlan.Parse(input,Token).Stops[("main","a")];
            }
            Check(Predicate("date:current","==","02-03-1").Expected=="2-3-1","normalize date parts");
            Check(Predicate("stat:money","==","+12").Expected=="12","normalize numeric conditions");
            Reject(() => Predicate("date:current",">=","2-3-1"));
            Reject(() => Predicate("date:current","==","2-13-1"));
            Reject(() => Predicate("date:current","==","2-3-4"));
            Reject(() => Predicate("quest:a","!=","unknown"));
            Reject(() => Predicate("event_task:a","==","not valid"));
            Reject(() => Predicate("stat:money","==","e90"));
            Reject(() => DevDebugPlan.Parse(Json(@"""watch"":[""date:other""]"),Token));
            Reject(() => DevDebugPlan.Parse(Json(@"""initial"":{""date:current"":""2-3-1""}"),Token));
            Reject(() => DevDebugPlan.Parse(Json(@"""initial"":{""stat:money"":""9999999999999999""}"),Token));
            Reject(() => DevDebugPlan.Parse(Json(@"""initial"":{""affinity:A"":""101""}"),Token));
            Reject(() => DevDebugPlan.Parse(Json(@"""initial"":{""item:misc:3"":""-1""}"),Token));
            Reject(() => DevDebugPlan.Parse(Json(@"""initial"":{""flag:door"":""2""}"),Token));
            Reject(() => DevDebugPlan.Parse(Json(@"""initial"":{""event_task:join"":""*""}"),Token));
            Reject(() => DevDebugPlan.Parse(Json(@"""command"":""untrusted"""),Token));
            Reject(() => DevDebugPlan.Parse(Json(@"""watch"":[""x\n""]"),Token));
            var tooMany = new List<object>();
            for (int i=0;i<33;i++) tooMany.Add("custom_flag:k"+i);
            var bad = Json(@"""watch"":[]");
            bad["watch"] = tooMany;
            Reject(() => DevDebugPlan.Parse(bad,Token));
            Row command = Json(@"""nonce"":"""+Next+@""",""visit"":2,""cmd"":""set"",""key"":""flag:door"",""value"":""1""");
            Check(DevDebugPlan.ValidateCommand(command,Token,2,true)=="set","paused edit");
            Reject(() => DevDebugPlan.ValidateCommand(command,Next,2,true));
            Reject(() => DevDebugPlan.ValidateCommand(command,Token,3,true));
            Reject(() => DevDebugPlan.ValidateCommand(command,Token,2,false));
            command["cmd"] = "save";
            Reject(() => DevDebugPlan.ValidateCommand(command,Token,2,true));
            command["cmd"] = "set";

            string directory = Path.Combine(root,"debug");
            Directory.CreateDirectory(directory);
            string prefix = Path.Combine(directory,Token);
            var log = new DevDebugLog(prefix+".route",Token);
            Check(log.ReadPlan()==null,"ordinary F5 lacks debug plan");
            Reject(() => new DevDebugLog(prefix+".route","../wrong"));
            File.WriteAllText(prefix+".debug-plan.json",ScenarioState.ToJson(src));
            Check(log.ReadPlan().Initial["quest:join"] == "active" && log.ReadPlan() == null,
                "consume one request plan exactly once");
            string cmd = prefix+".debug-command.json";
            File.WriteAllText(cmd,ScenarioState.ToJson(command));
            Check(log.ReadCommand()["key"] as string == "flag:door" && !File.Exists(cmd),"claim once");
            File.WriteAllText(cmd,ScenarioState.ToJson(command));
            Reject(() => log.ReadCommand());
            log.Append("change","main","door",2,new Row {{"key","custom_flag:钥匙"},{"after","5"}});
            log.Flush();
            log.Publish(new Row {{"state","running"}});
            log.Publish(new Row {{"state","closed"}});
            var record = ScenarioJson.Object(MiniJson.Parse(File.ReadAllText(prefix+".debug.trace")));
            var status = ScenarioJson.Object(MiniJson.Parse(File.ReadAllText(prefix+".debug.json")));
            Check(ScenarioJson.Int(record,"seq",1,1) == 1 && (string)record["node"] == "door"
                && (string)record["after"] == "5" && (string)status["state"] == "closed"
                && (string)status["request_id"] == Token,"debug log publication");

            var preview = new ModPackage {
                Id="lom_modkit_preview",CampaignId="lom_modkit_preview",
                PackageFingerprint=new string('a',64),PackagePath="__lom_modkit_preview.lommod",
                Campaign=new CampaignConfig{Id="lom_modkit_preview"}
            };
            var previous = ModPlayModeSession.Selected;
            string slot = CampaignIdentity.SaveSlot(preview.CampaignId);
            try
            {
                ModQuestSession.Reset();
                ModPlayModeSession.Select(ModPlayModeKind.Original);
                Reject(() => ModQuestSession.SetForPreview(preview,slot,"rescue","completed"));
                ModPlayModeSession.Select(ModPlayModeKind.Campaign);
                ModCampaignState.Enter(preview);
                Reject(() => ModQuestSession.SetForPreview(preview,"official","rescue","completed"));
                ModQuestSession.SetForPreview(preview,slot,"rescue","completed");
                Check(ModQuestSession.Read(preview,"rescue")=="completed","temporary task value");
                ModQuestSession.SetForPreview(preview,slot,"rescue","inactive");
                Check(ModQuestSession.Read(preview,"rescue")=="inactive","clear test task");
                preview.PackagePath = "renamed.lommod";
                Reject(() => ModQuestSession.SetForPreview(preview,slot,"rescue","completed"));
            }
            finally
            {
                ModQuestSession.Reset();
                ModCampaignState.Clear();
                ModPlayModeSession.Select(previous);
            }
            Console.WriteLine("F5 debugger policy, route, local protocol and slot isolation PASS");
        }
    }
}
