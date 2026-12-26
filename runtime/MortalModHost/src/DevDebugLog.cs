using System;
using System.Collections.Generic;
using System.IO;
using System.Text;

namespace MortalModHost
{
    // Every file name is derived from the Host-generated route path. Nothing
    // provided by a MOD, a watch key or an incoming command is used as a path.
    internal sealed class DevDebugLog
    {
        private readonly string _prefix, _request;
        private readonly Encoding _utf8 = new UTF8Encoding(false,true);
        private readonly StringBuilder _pending = new StringBuilder();
        private readonly HashSet<string> _nonces = new HashSet<string>(StringComparer.Ordinal);
        private int _seq, _bytes;
        private bool _closed;
        internal int Sequence => _seq;

        internal DevDebugLog(string route,string request)
        {
            if (!DevDebugPlan.ValidToken(request) || Path.GetFileName(route) != request + ".route")
                throw new ArgumentException("调试文件须属于本次试玩");
            _prefix = Path.ChangeExtension(route,".debug");
            _request = request;
        }

        private static void CheckFile(string path,long max)
        {
            var file = new FileInfo(path);
            if ((file.Attributes & (FileAttributes.Directory|FileAttributes.ReparsePoint)) != 0 ||
                file.Length > max) throw new IOException("调试文件不是有效的普通文件");
        }

        private Dictionary<string,object> Claim(string suffix,long max)
        {
            string path = _prefix + suffix;
            if (!File.Exists(path)) return null;
            CheckFile(path,max);
            string taken = path + "." + Guid.NewGuid().ToString("N");
            File.Move(path,taken);
            try
            {
                CheckFile(taken,max);
                return ScenarioJson.Object(MiniJson.Parse(File.ReadAllText(taken,_utf8)));
            }
            finally { File.Delete(taken); }
        }

        internal DevDebugPlan ReadPlan()
        {
            var root = Claim("-plan.json",256 * 1024);
            return root == null ? null : DevDebugPlan.Parse(root,_request);
        }

        internal Dictionary<string,object> ReadCommand()
        {
            var root = Claim("-command.json",8192);
            if (root == null) return null;
            DevDebugPlan.ValidateEnvelope(root,_request);
            var nonce = ScenarioJson.Text(root,"nonce");
            if (!DevDebugPlan.ValidToken(nonce) || _nonces.Count >= 10000 || !_nonces.Add(nonce))
                throw new InvalidOperationException("命令编号无效、重复或本轮已达上限");
            return root;
        }

        internal void Publish(Dictionary<string,object> state)
        {
            string target = _prefix + ".json";
            string temp = target + "." + Guid.NewGuid().ToString("N");
            state["format"] = 1;
            state["request_id"] = _request;
            state["time_ms"] = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
            state["seq"] = _seq;
            try
            {
                File.WriteAllText(temp,ScenarioState.ToJson(state),_utf8);
                if (File.Exists(target))
                {
                    CheckFile(target,256*1024);
                    File.Replace(temp,target,null);
                }
                else File.Move(temp,target);
            }
            finally { if (File.Exists(temp)) File.Delete(temp); }
        }

        internal void Append(string kind,string script,string node,int visit,Dictionary<string,object> fields)
        {
            if (_closed) return;
            if (_seq >= 100000 || _bytes >= 32*1024*1024)
            {
                kind = "limit";
                fields = new Dictionary<string,object> { {"message","本轮调试记录已达上限，实时断点和监视仍然可用。"} };
                _closed = true;
            }
            fields["request_id"] = _request;
            fields["kind"] = kind;
            fields["seq"] = ++_seq;
            fields["script"] = script;
            fields["node"] = node;
            fields["visit"] = visit;
            fields["time_ms"] = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
            ScenarioState.AppendJson(_pending,fields);
            _pending.AppendLine();
            if (_pending.Length >= 32768) Flush();
        }

        internal void Flush()
        {
            if (_pending.Length == 0) return;
            string path = _prefix + ".trace";
            if (File.Exists(path)) CheckFile(path,34*1024*1024);
            string text = _pending.ToString();
            File.AppendAllText(path,text,_utf8);
            _bytes += _utf8.GetByteCount(text);
            _pending.Clear();
        }
    }
}
