using System;
using System.Collections;
using System.Collections.Generic;
using BepInEx.Logging;
using Mortal.Core;
using UnityEngine;

namespace MortalModHost
{
    /// <summary>
    /// 从所属 MOD 包播放自定义音频。剧情使用当前演出包，战斗由 Host 提供会话所属包。
    /// 流式解码后走 winmm waveOut，不经过 Unity 混音器（Wwise 工程里 AudioSource 经常无声）。
    /// </summary>
    internal static partial class CustomAudioPlayer
    {
        internal static ManualLogSource Log;

        private static MonoBehaviour _host;
        private static NativePcmPlayer _music;
        private static readonly List<NativePcmPlayer> Sounds = new List<NativePcmPlayer>();
        private static NativePcmPlayer _env;
        private static NativePcmPlayer _voice;
        private static Coroutine _musicFade;
        private static Coroutine _envFade;
        private static Coroutine _soundCleanup;
        private static string _currentMusic = "";
        private static string _currentVoice = "";

        internal static string CurrentMusic
        {
            get { return _music != null && _music.IsPlaying ? _currentMusic : ""; }
        }

        internal static string CurrentVoice
        {
            get { return _voice != null && _voice.IsPlaying ? _currentVoice : ""; }
        }

        /// <summary>
        /// 自定义切歌时会主动调 <c>SoundManager.StopMusic</c> 清官方 BGM。
        /// 该调用必须只停 Wwise，不能反过来把即将开播的自定义通道也掐掉。
        /// </summary>
        internal static bool SuppressOfficialStopHook;

        public static void Init(MonoBehaviour host)
        {
            _host = host;
            if (_music == null) _music = new NativePcmPlayer();
            if (_env == null) _env = new NativePcmPlayer();
            if (_voice == null) _voice = new NativePcmPlayer();
        }

        public static void StopAllImmediate()
        {
            try
            {
                CancelBlend();
                StopCoroutine(ref _musicFade);
                StopCoroutine(ref _envFade);
                StopCoroutine(ref _soundCleanup);
                if (_music != null) _music.Stop();
                _currentMusic = "";
                if (_env != null) _env.Stop();
                OfficialSounds.Clear();
                foreach (NativePcmPlayer sound in Sounds) sound.Dispose();
                Sounds.Clear();
            }
            catch (Exception ex)
            {
                if (Log != null) Log.LogWarning("停止自定义音频失败：" + ex.Message);
            }
        }

        public static void StopVoice()
        {
            try
            {
                if (_voice != null) _voice.Stop();
                _currentVoice = "";
            }
            catch (Exception ex)
            {
                if (Log != null) Log.LogWarning("停止对白语音失败：" + ex.Message);
            }
        }

        public static void StopEverything()
        {
            StopAllImmediate();
            StopVoice();
        }

        public static bool PlayVoice(string name)
        {
            StopVoice();
            if (string.IsNullOrEmpty(name))
                return true;
            return PlayKeyed(name, _voice, ModOverlay.CurrentPackage, loop: false, isMusic: false);
        }

        public static void ReleaseAll()
        {
            StopEverything();
        }

        public static bool PlayMusic(string name)
        {
            return PlayMusic(name, ModOverlay.CurrentPackage);
        }

        internal static bool PlayMusic(string name, ModPackage package)
        {
            // 先掐掉本通道残留（含 fade），再停官方 BGM，避免两轨叠在一起。
            StopMusicImmediate();
            return PlayKeyed(name, _music, package, loop: true, isMusic: true);
        }

        // Only track one-shots requested through the current MOD's LuaManager.
        // IDs are instance-specific, so a subsequent replay is not faded.
        private static readonly List<uint> OfficialSounds = new List<uint>();
        internal static bool PlayOfficialSound(string key)
        {
            if (SoundManager.Instance == null) return false;
            OfficialSounds.RemoveAll(id => AkSoundEngine.GetEventIDFromPlayingID(id) == 0);
            uint playing = AkSoundEngine.PostEvent("Sound_" + key, SoundManager.Instance.gameObject);
            if (playing == 0) return false;
            OfficialSounds.Add(playing);
            return true;
        }

        internal static void FadeOutSounds(float seconds)
        {
            if (float.IsNaN(seconds) || float.IsInfinity(seconds) || seconds < 0)
                throw new ArgumentException("淡出秒数必须是非负有限值");
            int ms = (int)Math.Min(int.MaxValue, Math.Round(seconds * 1000.0));
            foreach (uint playing in OfficialSounds)
                if (AkSoundEngine.GetEventIDFromPlayingID(playing) != 0)
                    AkSoundEngine.StopPlayingID(playing, ms);
            OfficialSounds.Clear();
            CollectFinishedSounds();
            foreach (var player in Sounds.ToArray())
            {
                if (seconds <= 0 || _host == null) player.Stop();
                else _host.StartCoroutine(FadeSound(player, seconds));
            }
        }

        private static IEnumerator FadeSound(NativePcmPlayer player, float seconds)
        {
            float start = player.Volume;
            float elapsed = 0;
            while (Sounds.Contains(player) && player.IsPlaying)
            {
                elapsed += Time.unscaledDeltaTime;
                if (elapsed >= seconds) { player.Stop(); yield break; }
                // Overlapping fades must never turn a fading sound back up.
                player.SetVolume(Mathf.Min(player.Volume, Mathf.Lerp(start, 0, elapsed / seconds)));
                yield return null;
            }
        }

        public static bool PlaySound(string name)
        {
            // A one-shot owns its playback instance: replaying the same clip
            // must not call NativePcmPlayer.Play/Stop on an earlier instance.
            CollectFinishedSounds();
            var player = new NativePcmPlayer();
            if (!PlayKeyed(name, player, ModOverlay.CurrentPackage, loop: false, isMusic: false))
            {
                player.Dispose();
                return false;
            }
            Sounds.Add(player);
            if (_host != null && _soundCleanup == null)
                _soundCleanup = _host.StartCoroutine(CleanupSounds());
            return true;
        }

        private static IEnumerator CleanupSounds()
        {
            // Assign the coroutine handle before it can finish synchronously.
            yield return null;
            while (Sounds.Count > 0)
            {
                CollectFinishedSounds();
                if (Sounds.Count > 0) yield return null;
            }
            _soundCleanup = null;
        }

        private static void CollectFinishedSounds()
        {
            for (int index = Sounds.Count - 1; index >= 0; --index)
            {
                if (Sounds[index].IsPlaying) continue;
                Sounds[index].Dispose();
                Sounds.RemoveAt(index);
            }
        }

        public static bool PlayEnv(string name)
        {
            return PlayKeyed(name, _env, ModOverlay.CurrentPackage, loop: true, isMusic: false);
        }

        public static void StopMusicImmediate()
        {
            if (_switchingBus) return;
            try
            {
                CancelBlend();
                StopCoroutine(ref _musicFade);
                if (_music != null) _music.Stop();
                _currentMusic = "";
            }
            catch (Exception ex)
            {
                if (Log != null) Log.LogWarning("停止自定义音乐失败：" + ex.Message);
            }
        }

        public static void StopEnvImmediate()
        {
            try
            {
                StopCoroutine(ref _envFade);
                if (_env != null) _env.Stop();
            }
            catch (Exception ex)
            {
                if (Log != null) Log.LogWarning("停止自定义环境音失败：" + ex.Message);
            }
        }

        public static bool IsCustomMusicPlaying()
        {
            return _music != null && _music.IsPlaying;
        }

        public static bool IsCustomEnvPlaying()
        {
            return _env != null && _env.IsPlaying;
        }

        public static void FadeOutMusic(float seconds)
        {
            if (_music == null || !_music.IsPlaying)
                return;
            StopCoroutine(ref _musicFade);
            if (_host == null || seconds <= 0f)
            {
                StopMusicImmediate();
                return;
            }
            _musicFade = _host.StartCoroutine(FadeThenStop(_music, seconds, StopMusicImmediate));
        }

        public static void FadeOutEnv(float seconds)
        {
            if (_env == null || !_env.IsPlaying)
                return;
            StopCoroutine(ref _envFade);
            if (_host == null || seconds <= 0f)
            {
                StopEnvImmediate();
                return;
            }
            _envFade = _host.StartCoroutine(FadeThenStop(_env, seconds, StopEnvImmediate));
        }

        private static bool PlayKeyed(string name, NativePcmPlayer player, ModPackage package,
            bool loop, bool isMusic, bool blend = false)
        {
            long begin = DevDebugSession.Timer();
            int bytes = 0;
            if (begin == 0) return PlayContent(name,player,package,loop,isMusic,blend,out bytes);
            bool ok = false;
            try { return ok = PlayContent(name,player,package,loop,isMusic,blend,out bytes); }
            finally { DevDebugSession.Asset("音频启动 " + name,bytes,begin,ok); }
        }

        private static bool PlayContent(string name, NativePcmPlayer player, ModPackage package,
            bool loop,bool isMusic,bool blend,out int bytes)
        {
            bytes = 0;
            ContentRef parsed;
            string error;
            if (!ContentRef.TryParse(name, out parsed, out error))
            {
                if (Log != null) Log.LogWarning("自定义音频引用无效：" + error);
                return false;
            }
            if (package == null)
            {
                if (Log != null) Log.LogWarning("当前没有演出中的 Mod，无法播放 " + parsed.Raw);
                return false;
            }
            UserContent content;
            if (!package.TryGetUserContent(parsed.ContentId, out content) || content == null || content.Bytes == null)
            {
                if (Log != null)
                    Log.LogWarning("Mod " + package.Id + " 的包内找不到用户音频 " + parsed.Raw);
                return false;
            }
            bytes = content.Bytes.Length;
            if (player == null)
            {
                if (Log != null) Log.LogWarning("自定义音频播放器未初始化");
                return false;
            }

            if (isMusic && !blend)
                StopOfficialMusic();

            try
            {
                if (isMusic && !blend)
                    StopCoroutine(ref _musicFade);
                else if (player == _env)
                    StopCoroutine(ref _envFade);
                string ext = System.IO.Path.GetExtension(content.MainFile ?? "");
                player.SetVolume(blend ? 0f : GameVolume(isMusic || player == _env));
                string reference = parsed.Raw;
                player.Play(content.Bytes, ext, loop, reason =>
                    Log?.LogWarning("自定义音频播放失败 " + reference + "：" + reason));
                if (isMusic && !blend) _currentMusic = parsed.Raw;
                else if (player == _voice) _currentVoice = parsed.Raw;
                if (Log != null)
                    Log.LogInfo("自定义音频开始播放：" + parsed.Raw + "（waveOut 流式 " + ext + "）");
                return true;
            }
            catch (Exception ex)
            {
                if (Log != null) Log.LogWarning("自定义音频播放失败 " + parsed.Raw + "：" + ex.Message);
                return false;
            }
        }

        private static float GameVolume(bool musicLike)
        {
            try
            {
                float master = SystemSettings.MasterVolume / 100f;
                float bus = musicLike
                    ? SystemSettings.MusicVolume / 100f
                    : SystemSettings.SoundVolume / 100f;
                float v = master * bus;
                if (v < 0f) v = 0f;
                if (v > 1f) v = 1f;
                return v;
            }
            catch
            {
                return 1f;
            }
        }

        private static IEnumerator FadeThenStop(NativePcmPlayer player, float seconds, Action done)
        {
            float elapsed = 0f;
            float start = GameVolume(player == _music || player == _env);
            while (elapsed < seconds && player != null && player.IsPlaying)
            {
                elapsed += Time.unscaledDeltaTime;
                try { player.SetVolume(Mathf.Lerp(start, 0f, Mathf.Clamp01(elapsed / seconds))); }
                catch { break; }
                yield return null;
            }
            if (done != null)
                done();
        }

        private static void StopOfficialMusic()
        {
            bool previous = SuppressOfficialStopHook;
            SuppressOfficialStopHook = true;
            try
            {
                if (SoundManager.Instance != null)
                    SoundManager.Instance.StopMusic();
            }
            catch (Exception ex)
            {
                if (Log != null) Log.LogDebug("停止官方音乐失败：" + ex.Message);
            }
            finally
            {
                SuppressOfficialStopHook = previous;
            }
        }

        private static void StopCoroutine(ref Coroutine routine)
        {
            if (routine != null && _host != null)
            {
                try { _host.StopCoroutine(routine); } catch { }
            }
            routine = null;
        }
    }
}
