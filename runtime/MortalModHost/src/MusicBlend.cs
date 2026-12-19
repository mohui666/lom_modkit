using System;
using System.Collections;
using Mortal.Core;
using Mortal.Story;
using UnityEngine;

namespace MortalModHost
{
    internal static partial class CustomAudioPlayer
    {
        private static Coroutine _blend;
        private static NativePcmPlayer _outgoing;
        private static bool _switchingBus;

        internal static void CancelBlend()
        {
            StopCoroutine(ref _blend);
            ReleaseOutgoing();
        }

        private static void ReleaseOutgoing()
        {
            var old = _outgoing;
            _outgoing = null;
            if (old != null) old.Dispose();
        }

        private static void StartStoryMusic(string name, float seconds)
        {
            // Retain the story name lookup, including GameplayMusic's mappings.
            // During the native call, the outgoing PCM track must keep playing.
            if (LuaManager.Instance == null || SoundManager.Instance == null) return;
            _switchingBus = true;
            try
            {
                LuaManager.Instance.PlayMusic(name);
                SoundManager.Instance.FadeInMusic(0, 0);
                SoundManager.Instance.FadeInMusic(100, Mathf.RoundToInt(seconds * 1000f));
            }
            finally { _switchingBus = false; }
        }

        internal static void Crossfade(string name, float seconds)
        {
            if (string.IsNullOrWhiteSpace(name) || !(seconds > 0f && seconds <= 60f) || _host == null)
                throw new ArgumentException("请检查交叉淡化的曲名和时长");
            bool custom = ContentRef.IsUserRef(name);
            bool outgoing = IsCustomMusicPlaying();
            NativePcmPlayer next = null;
            if (custom)
            {
                // Prepare before touching the existing track. A missing asset
                // must not cause an otherwise valid performance to go silent.
                next = new NativePcmPlayer();
                if (!PlayKeyed(name, next, ModOverlay.CurrentPackage, true, true, true))
                {
                    next.Dispose();
                    return;
                }
            }
            CancelBlend();
            StopCoroutine(ref _musicFade);
            if (outgoing)
            {
                _outgoing = _music;
                _music = null;
            }
            if (_music != null) _music.Dispose();
            _music = next ?? new NativePcmPlayer();
            _currentMusic = custom ? name : "";
            if (outgoing && !custom)
                StartStoryMusic(name, seconds);
            if (!outgoing && SoundManager.Instance != null)
            {
                // Native songs share the BackgroundMusic RTPC and cannot
                // hold different gains. Use a half-out/half-in handover there.
                SoundManager.Instance.FadeOutMusic(0, Mathf.RoundToInt((custom ? 1000f : 500f) * seconds));
            }
            _blend = _host.StartCoroutine(Blend(name, seconds, custom, !custom && !outgoing));
        }

        private static IEnumerator Blend(string name, float seconds, bool custom, bool shared)
        {
            float elapsed = 0f;
            bool switched = false;
            float from = _outgoing != null ? _outgoing.Volume : 0f;
            while (elapsed < seconds)
            {
                yield return null;
                elapsed += Time.deltaTime;
                float fraction = Mathf.Clamp01(elapsed / seconds);
                if (shared && !switched && fraction >= 0.5f)
                {
                    switched = true;
                    StartStoryMusic(name, Mathf.Max(0f, seconds - elapsed));
                }
                if (_outgoing != null) _outgoing.SetVolume(from * (1f - fraction));
                if (custom) _music.SetVolume(GameVolume(true) * fraction);
            }
            ReleaseOutgoing();
            _blend = null;
        }
    }
}
