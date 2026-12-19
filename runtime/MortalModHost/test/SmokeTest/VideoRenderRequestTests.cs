using System;
using System.IO;

namespace MortalModHost
{
    internal static class VideoRenderRequestTests
    {
        private static void VerifyStatus(string directory)
        {
            string path = Path.Combine(directory, "status.json");
            string final = Path.Combine(directory, "status.final.json");
            VideoRenderStatus.Write(directory, "preparing", 0, 0, "准备");
            VideoRenderStatus.Write(directory, "running", 30, 1, "第一秒");
            string previous = File.ReadAllText(path);
            Require(previous.Contains("第一秒") && !File.Exists(final), "missing progress");
            if (Environment.OSVersion.Platform == PlatformID.Win32NT)
            {
                foreach (string state in new[] { "complete", "error", "cancelled" })
                {
                    using (File.Open(path, FileMode.Open, FileAccess.Read, FileShare.Read))
                    {
                        VideoRenderStatus.Write(directory, "running", 60, 2, "第二秒");
                        Require(File.ReadAllText(path) == previous && !File.Exists(final), "locked progress was changed");
                        VideoRenderStatus.Write(directory, state, 90, 3, "最终结果");
                        Require(File.ReadAllText(final).Contains("\"state\":\"" + state + "\""), "lost final " + state);
                    }
                    File.Delete(final);
                }
                Require(!File.Exists(path + ".tmp"), "locked progress left a temporary file");
            }
            VideoRenderStatus.Write(directory, "complete", 120, 4, "完成");
            Require(File.ReadAllText(path).Contains("\"frames\":120") && !File.Exists(final), "normal result lost");
        }

        internal static void Run()
        {
            string directory = Path.Combine(Path.GetTempPath(), "lom-video-request-" + Guid.NewGuid().ToString("N"));
            System.IO.Directory.CreateDirectory(directory);
            try
            {
                VerifyStatus(directory);
                string path = Path.Combine(directory, "preview.json");
                string ordinary = "{\"format\":1,\"mod_id\":\"lom_modkit_preview\",\"script_id\":\"main\",\"node_id\":\"start\"";
                File.WriteAllText(path, ordinary + "}");
                PreviewRequest preview; string error;
                Require(PreviewRequest.TryRead(path, out preview, out error) && preview.VideoRenderId == null, "old F5 request rejected");
                foreach (string id in new[] { "../outside", "", "0123" })
                {
                    File.WriteAllText(path, ordinary + ",\"video_render_id\":\"" + id + "\"}");
                    Require(!PreviewRequest.TryRead(path, out preview, out error), "unsafe video id accepted");
                }
                File.WriteAllText(path, ordinary + ",\"video_render_id\":\"0123456789abcdef0123456789abcdef\"}");
                Require(PreviewRequest.TryRead(path, out preview, out error), error);
                string encoder = Path.Combine(directory, "ffmpeg.exe"); File.WriteAllText(encoder, "test encoder path");
                string valid = "{\"format\":1,\"width\":1280,\"height\":720,\"fps\":30,\"choice_hold\":1.5,\"max_seconds\":3600,"
                    + "\"encoder\":\"" + encoder.Replace("\\", "\\\\") + "\",\"auto_speed\":\"game\",\"entry_story\":\"main\",\"entry_node\":\"start\","
                    + "\"choices\":{\"main/route\":1},\"terminal_nodes\":[\"main/end\"],\"terminal_cards\":[]}";
                string request = Path.Combine(directory, "request.json"); File.WriteAllText(request, valid);
                var parsed = VideoRenderRequest.Read(directory, preview);
                Require(parsed.Choices["main/route"] == 1 && parsed.Terminals.Contains("main/end") && parsed.EndNode == null,
                    "legacy route was changed");
                Require(parsed.ResolveChoice("main/route", 3, i => true) == 1, "available preset was ignored");
                Require(parsed.ResolveChoice("main/auto", 3, i => i == 2) == 2, "default chose a disabled button");
                bool invalidRoute = false;
                try { parsed.ResolveChoice("main/route", 3, i => i != 1); }
                catch (InvalidOperationException) { invalidRoute = true; }
                Require(invalidRoute, "old request silently changed an explicit route");
                string conditional = valid.Substring(0, valid.Length - 1) + ",\"conditional_choices\":[\"main/route\"]}";
                File.WriteAllText(request, conditional);
                parsed = VideoRenderRequest.Read(directory, preview);
                Require(parsed.ResolveChoice("main/route", 3, i => i != 1) == 0, "locked preset did not fall back");
                Require(parsed.ResolveChoice("main/route", 3, i => i == 2) == 2, "fallback lost the original slot");
                Require(parsed.ResolveChoice("main/route", 3, i => true) == 1, "previous fallback replaced the preset");
                foreach (int count in new[] { 1, 3 })
                {
                    invalidRoute = false;
                    try { parsed.ResolveChoice("main/route", count, i => count == 1); }
                    catch (InvalidOperationException) { invalidRoute = true; }
                    Require(invalidRoute, "invalid slot or fully locked menu was accepted");
                }
                string segment = valid.Substring(0, valid.Length - 1).Replace("\"format\":1", "\"format\":2")
                    + ",\"end_node\":\"clip_end\"}";
                File.WriteAllText(request, segment);
                parsed = VideoRenderRequest.Read(directory, preview);
                Require(parsed.EntryStory == "main" && parsed.EntryNode == "start" && parsed.EndNode == "clip_end",
                    "segment boundaries were changed");
                string retake = valid.Substring(0, valid.Length - 1) +
                    ",\"retake\":{\"start\":5,\"return_visit\":6,\"return_frames\":75,\"return_location\":\"main/next\"}}";
                File.WriteAllText(request, retake);
                parsed = VideoRenderRequest.Read(directory, preview);
                Require(parsed.SkipVisits == 5 && parsed.ReturnVisit == 6 && parsed.ReturnLength == 75 && parsed.ReturnLocation == "main/next",
                    "retake bounds were changed");
                foreach (string invalid in new[] {
                    conditional.Replace("[\"main/route\"]", "[\"main/unlisted\"]"),
                    conditional.Replace("[\"main/route\"]", "false"),
                    valid.Replace("\"fps\":30", "\"fps\":30.5"),
                    retake.Replace("\"return_frames\":75", "\"return_frames\":0"),
                    retake.Replace("\"return_visit\":6", "\"return_visit\":5"),
                    retake.Replace("\"start\":5", "\"start\":-1"),
                    valid.Replace("\"main/route\":1", "\"main/route\":-1"), valid.Replace("\"entry_node\":\"start\"", "\"entry_node\":\"other\""),
                    valid.Replace("\"format\":1", "\"format\":2"), segment.Replace("\"format\":2", "\"format\":1"),
                    segment.Replace("\"clip_end\"", "\"main/other\"") })
                {
                    File.WriteAllText(request, invalid);
                    bool rejected = false;
                    try { VideoRenderRequest.Read(directory, preview); } catch (FormatException) { rejected = true; }
                    Require(rejected, "invalid video request accepted");
                }
            }
            finally { System.IO.Directory.Delete(directory, true); }
            Console.WriteLine("PASS native video request routing, old F5 and invalid job rejection (offline)");
        }

        private static void Require(bool value, string message) { if (!value) throw new Exception(message); }
    }
}
