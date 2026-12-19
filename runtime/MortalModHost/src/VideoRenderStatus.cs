using System;
using System.Collections.Generic;
using System.IO;
using System.Text;

namespace MortalModHost
{
    internal static class VideoRenderStatus
    {
        // Windows ReplaceFile can briefly deny reads, or fail if an indexer
        // opened the previous snapshot without FILE_SHARE_DELETE. A progress
        // report must never be able to abort the capture that it describes.
        internal static void Write(string directory, string state, int frames, double seconds, string message)
        {
            string json = ScenarioState.ToJson(new Dictionary<string, object>
            {
                {"state",state}, {"frames",frames}, {"seconds",seconds}, {"message",message}
            });
            bool terminal = state == "complete" || state == "cancelled" || state == "error";
            try
            {
                Publish(Path.Combine(directory, "status.json"), json);
            }
            catch (IOException error) when (IsBusy(error))
            {
                // Progress will be refreshed on the next tick. A final result
                // cannot wait for another tick, and must also survive a reader
                // that keeps status.json locked until the worker exits.
                if (terminal) Publish(Path.Combine(directory, "status.final.json"), json);
            }
        }

        private static bool IsBusy(IOException error)
        {
            int code = error.HResult & 0xffff;
            // Unity Mono can report a generic IOException with no Win32 code.
            return code == 32 || code == 33
                || error.Message.StartsWith("Sharing violation on path", StringComparison.OrdinalIgnoreCase);
        }

        private static void Publish(string path, string json)
        {
            string temporary = path + ".tmp";
            File.WriteAllText(temporary, json, new UTF8Encoding(false));
            try
            {
                if (File.Exists(path)) File.Replace(temporary, path, null);
                else File.Move(temporary, path);
            }
            catch
            {
                try { File.Delete(temporary); }
                catch (IOException) { }
                catch (UnauthorizedAccessException) { }
                throw;
            }
        }
    }
}
