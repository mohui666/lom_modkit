using System;
using System.Collections;
using System.Collections.Generic;
using System.Linq;
using Fungus;
using HarmonyLib;
using Mortal.Core;
using Mortal.Story;
using UnityEngine;
using UnityEngine.AddressableAssets;
using UnityEngine.ResourceManagement.AsyncOperations;
using UnityEngine.UI;
using UnityObject = UnityEngine.Object;

namespace MortalModHost
{
    internal static class ActivityMenuAppearance
    {
        private sealed class Visuals
        {
            internal readonly List<GameObject> Images = new List<GameObject>();
            internal readonly List<Sprite> Sprites = new List<Sprite>();
            internal readonly List<Texture2D> Textures = new List<Texture2D>();
            internal readonly List<AsyncOperationHandle<Sprite>> Handles = new List<AsyncOperationHandle<Sprite>>();
            internal readonly List<(CanvasGroup Group, float Alpha, bool Raycasts, bool Added)> Hidden =
                new List<(CanvasGroup, float, bool, bool)>();
        }

        private static readonly Dictionary<CustomMenuDialog, Visuals> Active =
            new Dictionary<CustomMenuDialog, Visuals>();

        internal static IEnumerator Show(CustomMenuDialog dialog, string background, string character, string portrait)
        {
            Stage stage = Stage.GetActiveStage();
            if (dialog == null || MenuDialog.ActiveMenuDialog != dialog || stage == null || stage.PortraitCanvas == null)
                yield break;

            Clear(dialog);
            var visuals = new Visuals();
            Active.Add(dialog, visuals);
            Sprite backgroundSprite = null;
            Sprite portraitSprite = null;

            if (!string.IsNullOrEmpty(background))
            {
                if (background.StartsWith("user:", StringComparison.Ordinal))
                    backgroundSprite = UserSprite(visuals, background, "image", "");
                else
                    yield return Load(visuals, CombatBackgroundOverridePatch.OfficialViewAddress(background),
                        sprite => backgroundSprite = sprite);
                if (backgroundSprite == null) Warn("议题面板背景不可用：" + background);
            }

            if (!IsCurrent(dialog, visuals)) yield break;
            if (!string.IsNullOrEmpty(character))
            {
                if (character.StartsWith("user:", StringComparison.Ordinal))
                    portraitSprite = UserSprite(visuals, character, "character", portrait);
                else
                {
                    ModPackage package = ModOverlay.CurrentPackage;
                    if (package != null && package.CharacterExtensions.TryGetValue(character, out UserContent extension)
                        && extension.Portraits.TryGetValue(portrait, out string filename)
                        && extension.Files.TryGetValue(filename, out byte[] bytes))
                    {
                        portraitSprite = Decode(visuals, bytes, true);
                    }
                    else
                    {
                        yield return Load(visuals, PortraitAddress(character, portrait), sprite => portraitSprite = sprite);
                    }
                }
                if (portraitSprite == null) Warn("议题面板人物立绘不可用：" + character + "/" + portrait);
            }

            if (!IsCurrent(dialog, visuals)) yield break;
            Transform canvas = stage.PortraitCanvas.transform;
            if (backgroundSprite != null)
                ShowBackground(visuals, canvas, backgroundSprite);
            if (portraitSprite != null)
                ShowPortrait(visuals, stage, canvas, portraitSprite);
        }

        private static bool IsCurrent(CustomMenuDialog dialog, Visuals visuals)
        {
            return dialog != null && Active.TryGetValue(dialog, out var current) && ReferenceEquals(current, visuals);
        }

        private static IEnumerator Load(Visuals visuals, string address, Action<Sprite> loaded)
        {
            if (string.IsNullOrEmpty(address)) yield break;
            AsyncOperationHandle<Sprite> handle = Addressables.LoadAssetAsync<Sprite>(address);
            visuals.Handles.Add(handle);
            if (!handle.IsDone) yield return handle;
            if (handle.IsValid() && handle.Status == AsyncOperationStatus.Succeeded)
                loaded(handle.Result);
        }

        private static string PortraitAddress(string character, string portrait)
        {
            CharacterPlaceholder placeholder = CharacterPlaceholder.Instance;
            if (placeholder == null) return null;
            var config = Traverse.Create(placeholder).Field("_config").GetValue<StoryCharacterConfig>();
            StoryCharacterData data = config != null ? config.Get(character) : null;
            StoryCharaterImageItem[] items = data != null ? data.PortraitResourceList : null;
            if (items == null) return null;
            string key = string.IsNullOrEmpty(portrait) ? "normal" : portrait;
            var item = items.FirstOrDefault(value => value != null && value.Mapping != null && value.Mapping.Value == key);
            if (item == null && string.IsNullOrEmpty(portrait))
                item = items.FirstOrDefault(value => value != null && !string.IsNullOrEmpty(value.AddressKey));
            return item?.AddressKey;
        }

        private static Sprite UserSprite(Visuals visuals, string reference, string type, string portrait)
        {
            ModPackage package = ModOverlay.CurrentPackage;
            if (package == null || !ContentRef.TryParse(reference, out ContentRef parsed, out _)
                || !package.TryGetUserContent(parsed.ContentId, out UserContent content) || content.Type != type)
                return null;
            byte[] bytes = content.Bytes;
            if (type == "character" && !string.IsNullOrEmpty(portrait)
                && content.Portraits.TryGetValue(portrait, out string filename))
                content.Files.TryGetValue(filename, out bytes);
            return Decode(visuals, bytes, type == "character");
        }

        private static Sprite Decode(Visuals visuals, byte[] bytes, bool portrait)
        {
            if (bytes == null || bytes.Length == 0) return null;
            var texture = new Texture2D(2, 2, TextureFormat.RGBA32, false);
            if (!GifImageRuntime.Load(texture, bytes, portrait))
            {
                UnityObject.Destroy(texture);
                return null;
            }
            texture.wrapMode = TextureWrapMode.Clamp;
            texture.filterMode = FilterMode.Bilinear;
            Sprite sprite = Sprite.Create(texture, new Rect(0, 0, texture.width, texture.height), new Vector2(0.5f, 0.5f), 100f);
            visuals.Textures.Add(texture);
            visuals.Sprites.Add(sprite);
            return sprite;
        }

        private static Image AddImage(Visuals visuals, Transform canvas, Sprite sprite, string name, Vector2 min, Vector2 max)
        {
            var root = new GameObject(name, typeof(RectTransform), typeof(Image));
            visuals.Images.Add(root);
            RectTransform frame = root.GetComponent<RectTransform>();
            frame.SetParent(canvas, false);
            frame.anchorMin = min;
            frame.anchorMax = max;
            frame.offsetMin = Vector2.zero;
            frame.offsetMax = Vector2.zero;
            Image image = root.GetComponent<Image>();
            image.sprite = sprite;
            image.raycastTarget = false;
            return image;
        }

        private static void ShowBackground(Visuals visuals, Transform canvas, Sprite sprite)
        {
            Image image = AddImage(visuals, canvas, sprite, "lom_activity_background", Vector2.zero, Vector2.one);
            CustomImageRuntime.PlaceAboveBackground(image.transform);
            var ratio = image.gameObject.AddComponent<AspectRatioFitter>();
            ratio.aspectMode = AspectRatioFitter.AspectMode.EnvelopeParent;
            ratio.aspectRatio = sprite.rect.width / sprite.rect.height;
        }

        private static void ShowPortrait(Visuals visuals, Stage stage, Transform canvas, Sprite sprite)
        {
            foreach (Character actor in stage.CharactersOnStage)
                if (actor != null && actor.State.holder != null)
                    Hide(visuals, actor.State.holder.gameObject);
            foreach (string actor in CustomCharacterRuntime.ActiveCharacterIds())
                Hide(visuals, CustomCharacterRuntime.FilterHolder(actor));

            Image image = AddImage(visuals, canvas, sprite, "lom_activity_portrait",
                new Vector2(0.04f, 0f), new Vector2(0.43f, 0.85f));
            image.preserveAspect = true;
        }

        private static void Hide(Visuals visuals, GameObject holder)
        {
            if (holder == null) return;
            var group = holder.GetComponent<CanvasGroup>();
            bool added = group == null;
            if (added) group = holder.AddComponent<CanvasGroup>();
            if (visuals.Hidden.Any(item => item.Group == group)) return;
            visuals.Hidden.Add((group, group.alpha, group.blocksRaycasts, added));
            group.alpha = 0f;
            group.blocksRaycasts = false;
        }

        internal static void Clear(CustomMenuDialog dialog)
        {
            if (!Active.TryGetValue(dialog, out Visuals visuals)) return;
            Active.Remove(dialog);
            foreach (var item in visuals.Hidden)
            {
                if (item.Group == null) continue;
                item.Group.alpha = item.Alpha;
                item.Group.blocksRaycasts = item.Raycasts;
                if (item.Added) UnityObject.Destroy(item.Group);
            }
            foreach (GameObject image in visuals.Images)
                if (image != null)
                {
                    image.SetActive(false);
                    UnityObject.Destroy(image);
                }
            foreach (var handle in visuals.Handles)
                if (handle.IsValid()) Addressables.Release(handle);
            foreach (Sprite sprite in visuals.Sprites) UnityObject.Destroy(sprite);
            foreach (Texture2D texture in visuals.Textures) UnityObject.Destroy(texture);
        }

        internal static void ClearAll()
        {
            foreach (var dialog in new List<CustomMenuDialog>(Active.Keys)) Clear(dialog);
        }

        private static void Warn(string message) => LuaManagerPatch.Log?.LogWarning(message);
    }
}
