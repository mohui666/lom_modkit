# 活侠传 · LoM Modkit

目前版本為 **1.9.7**，支援遊戲 1.0.6001.5。按 F5 試玩時，可在遊戲裡預覽臺詞、表情與站位的變動，再寫回專案。也可匯入修訂稿、錄製演出節奏和比對兩版影片。

編輯長章節時，修改對白、復原和切換預覽路線會重用未變動的步驟。流程圖排版與圖片解碼可在背景執行。預設使用 Glow，Windows 也可執行 `lom-editor.exe --renderer wgpu`，以 DirectX 12 啟動。

新增的角色旋轉步驟預設會等動作完成。舊專案若出現連續旋轉被打斷的情況，請逐步啟用「等待動作完成」。

在大地圖上依序點選起點、途經點和終點。自動尋路會沿已知道路補齊中間點，也可在抵達指定地點時插入骰子檢定。

戰役或決鬥後直接回到同一作品預定的章節時，會保留戰前設定的自訂旗標。請將遊戲中的 Host 更新至 1.9.7。已有的 v3 作品無需重新匯出。

按 `Ctrl + Shift + D` 開啟[開發者工具](docs/chs/developer.md)。選取劇情進行批次編輯，也能為 F5 試玩設定條件斷點，或把實際走過的路線存為測試。自訂物品的用途可在「素材管理 → 作品素材」中修改。

在「匯出作品」選擇「智慧壓縮匯出」，可先比較檔案大小，再另存副本。共用重複素材時，玩家需使用 Host 1.8.5 或更新版本。

編輯器介面支援繁體中文。操作、格式與 API 文件統一維護最新版簡體中文，避免舊翻譯的選單與參數誤導。

[下載編輯器](https://github.com/mohui666/lom_modkit/releases/latest) · [中國大陸入口（轉至 GitHub）](https://toolbox.mahui.site/downloads/lom-modkit/v1.9.7/lom-editor.exe) · [更新內容](https://github.com/mohui666/lom_modkit/releases/tag/v1.9.7) · [最新文件](docs/cht/README.md) · [README](README.md)

升級後請退出遊戲，在「遊戲與 MOD」重新配置遊戲環境，將 Host 更新至 1.9.7，再重新啟動遊戲。

[F8 工坊與開發工具](docs/chs/software_usage.md#游戏内-mod-工坊与开发工具) · [決鬥背景](docs/chs/software_usage.md#查找官方背景)
