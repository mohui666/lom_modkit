using System;
using System.Collections.Generic;
using System.Text;

namespace MortalModHost
{
    // One visit can only produce one selection. The incoming Lua closure is
    // recorded before a disabled button is optionally hidden by the custom menu.
    // The base and derived method may both see that same closure.
    internal sealed class DevRoute
    {
        private readonly Dictionary<(string,string),int> _counts = new Dictionary<(string,string),int>();
        private readonly List<object> _options = new List<object>();
        private int _watchBytes;
        internal int Occurrence { get; private set; }
        internal bool WaitingForChoice { get; private set; }

        internal void Enter(string script,string node,string type)
        {
            var location = (script,node);
            _counts.TryGetValue(location,out var count);
            Occurrence = _counts[location] = count + 1;
            WaitingForChoice = type == "choice";
            _options.Clear();
        }

        internal void Register(object closure)
        {
            if (!WaitingForChoice || closure == null || _options.Count >= 256) return;
            if (_options.Count > 0 && ReferenceEquals(_options[_options.Count-1],closure)) return;
            _options.Add(closure);
        }

        internal int Select(object closure)
        {
            if (!WaitingForChoice || closure == null) return -1;
            for (int i=0;i<_options.Count;i++)
            {
                if (!ReferenceEquals(closure,_options[i])) continue;
                WaitingForChoice = false;
                _options.Clear();
                return i;
            }
            return -1;
        }

        // Hot path. This fixed envelope uses the same escaping and field order
        // as ScenarioState.ToJson. No per-step metadata map or sorted key list.
        internal void Append(StringBuilder target,string request,int sequence,string kind,
            string story,string node,long time,int option,Dictionary<string,string> watch)
        {
            target.Append("{\"kind\":");
            ScenarioState.AppendJson(target,kind);
            target.Append(",\"node\":");
            ScenarioState.AppendJson(target,node);
            target.Append(",\"occurrence\":").Append(Occurrence);
            if (kind == "choice") target.Append(",\"option\":").Append(option);
            target.Append(",\"request_id\":");
            ScenarioState.AppendJson(target,request);
            target.Append(",\"script\":");
            ScenarioState.AppendJson(target,story);
            target.Append(",\"seq\":").Append(sequence).Append(",\"time_ms\":").Append(time);
            if (kind == "enter" && watch != null && watch.Count != 0)
            {
                // Reserve room for the remaining route even with long watch keys.
                if (_watchBytes < 6 * 1024 * 1024)
                {
                    int start = target.Length;
                    target.Append(",\"watch\":");
                    ScenarioState.AppendJson(target,watch);
                    // UTF-8 <= 3 bytes per UTF-16 code unit including surrogate pairs.
                    _watchBytes += 3 * (target.Length-start);
                }
                else target.Append(",\"watch_limit\":true");
            }
            target.AppendLine("}");
        }
    }
}
