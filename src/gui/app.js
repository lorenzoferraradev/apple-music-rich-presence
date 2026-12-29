(function () {
  let latestSnapshot = null;
  let toastTimer = null;
  let appIdDirty = false;
  let lastTrackUrl = null;
  let lastArtworkUrl = null;

  function sendAction(action) {
    if (window.ipc && typeof window.ipc.postMessage === "function") {
      window.ipc.postMessage(JSON.stringify(action));
    }
  }

  function showToast(message, isError = false) {
    const el = document.getElementById("toast");
    el.textContent = message;
    el.classList.toggle("error", isError);
    el.classList.add("show");
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => el.classList.remove("show"), 2200);
  }

  function formatMmSs(secs) {
    if (secs === null || secs === undefined || !Number.isFinite(secs) || secs < 0) {
      return "--:--";
    }
    const whole = Math.floor(secs);
    const mins = Math.floor(whole / 60);
    const rem = whole % 60;
    return `${String(mins).padStart(2, "0")}:${String(rem).padStart(2, "0")}`;
  }

  function formatBytes(bytes) {
    if (!bytes) return "0 KB";
    if (bytes < 1024) return `${bytes} B`;
    return `${(bytes / 1024).toFixed(1)} KB`;
  }

  function applyTheme(theme) {
    const mode = theme === "light" ? "light" : "dark";
    document.documentElement.dataset.theme = mode;
    document.getElementById("themeQuickBtn").textContent = mode === "dark" ? "☀" : "☾";
    document.querySelectorAll("[data-theme-value]").forEach((btn) => {
      btn.classList.toggle("active", btn.dataset.themeValue === mode);
    });
  }

  function setCover(container, url) {
    if (!url) {
      if (container.querySelector("img")) {
        container.textContent = "♪";
      }
      return;
    }
    let img = container.querySelector("img");
    if (!img) {
      container.textContent = "";
      img = document.createElement("img");
      img.alt = "Album cover";
      container.appendChild(img);
    }
    if (img.src !== url) {
      img.src = url;
    }
  }

  function updateProgress(track) {
    const fill = document.getElementById("progressFill");
    const elapsedEl = document.getElementById("timeElapsed");
    const durationEl = document.getElementById("timeDuration");

    if (!track) {
      fill.style.width = "0%";
      elapsedEl.textContent = "--:--";
      durationEl.textContent = "--:--";
      return;
    }

    const nowSecs = Date.now() / 1000;
    let duration = track.duration_secs;
    let position = track.position_secs;

    if (track.is_playing && track.started_at_unix_secs !== null && track.ends_at_unix_secs !== null) {
      duration = Math.max(1, track.ends_at_unix_secs - track.started_at_unix_secs);
      position = Math.min(duration, Math.max(0, nowSecs - track.started_at_unix_secs));
    }

    if (duration && duration > 0 && position !== null && position !== undefined) {
      const pct = Math.min(100, Math.max(0, (position / duration) * 100));
      fill.style.width = `${pct.toFixed(1)}%`;
      elapsedEl.textContent = formatMmSs(position);
      durationEl.textContent = formatMmSs(duration);
    } else if (duration && duration > 0) {
      fill.style.width = "0%";
      elapsedEl.textContent = "--:--";
      durationEl.textContent = formatMmSs(duration);
    } else {
      fill.style.width = "0%";
      elapsedEl.textContent = "--:--";
      durationEl.textContent = "--:--";
    }
  }

  function renderSnapshot(snap) {
    latestSnapshot = snap;
    document.getElementById("appVersion").textContent = `v${snap.app_version}`;
    applyTheme(snap.settings.theme);

    // Sidebar status indicators
    const amDot = document.getElementById("amDot");
    const amText = document.getElementById("amStatusText");
    amText.textContent = snap.apple_music_status;
    amDot.className = "dot " + (snap.apple_music_status === "Playing" ? "ok" : snap.apple_music_status === "Paused" ? "warn" : "");

    const dcDot = document.getElementById("dcDot");
    const dcText = document.getElementById("dcStatusText");
    if (!snap.settings.enabled) {
      dcDot.className = "dot warn";
      dcText.textContent = "Disabled";
    } else if (snap.discord_connected) {
      dcDot.className = "dot ok";
      dcText.textContent = "Connected";
    } else {
      dcDot.className = "dot err";
      dcText.textContent = "Waiting";
    }

    document.getElementById("sidebarEnabledToggle").checked = snap.settings.enabled;
    document.getElementById("settingsEnabledToggle").checked = snap.settings.enabled;
    document.getElementById("autostartToggle").checked = snap.autostart;
    document.getElementById("showButtonToggle").checked = snap.settings.show_button;
    document.getElementById("syncStatusText").textContent = snap.sync_status;

    const debounceRange = document.getElementById("debounceRange");
    debounceRange.value = String(snap.settings.debounce_secs);
    document.getElementById("debounceValue").textContent = `${snap.settings.debounce_secs}s`;

    document.querySelectorAll("[data-style-value]").forEach((btn) => {
      btn.classList.toggle("active", btn.dataset.styleValue === snap.settings.display_style);
    });

    if (!appIdDirty) {
      const appIdInput = document.getElementById("appIdInput");
      appIdInput.value = snap.settings.discord_app_id || "";
      appIdInput.placeholder = `Default: ${snap.default_app_id}`;
    }

    // Now Playing Hero
    const track = snap.track;
    const openBtn = document.getElementById("openAppleMusicBtn");
    const heroBg = document.getElementById("heroBg");
    const heroCover = document.getElementById("heroCover");
    const previewCover = document.getElementById("discordPreviewCover");
    const previewPill = document.getElementById("discordPreviewPill");
    const previewHeader = document.getElementById("discordPreviewHeader");
    const previewDetails = document.getElementById("discordPreviewDetails");
    const previewState = document.getElementById("discordPreviewState");
    const previewAlbum = document.getElementById("discordPreviewAlbum");
    const previewButton = document.getElementById("discordPreviewButton");

    if (track) {
      document.getElementById("playbackPill").textContent = track.is_playing ? "Playing" : snap.apple_music_status;
      document.getElementById("metaSourcePill").textContent = track.metadata_source || "SMTC";
      document.getElementById("trackTitle").textContent = track.title;
      document.getElementById("trackArtist").textContent = track.artist;
      document.getElementById("trackAlbum").textContent = track.album || "";

      if (track.artwork_url !== lastArtworkUrl) {
        lastArtworkUrl = track.artwork_url;
        heroBg.style.backgroundImage = track.artwork_url ? `url("${track.artwork_url}")` : "none";
      }
      setCover(heroCover, track.artwork_url);
      setCover(previewCover, track.artwork_url);

      lastTrackUrl = track.track_url;
      openBtn.disabled = !track.track_url;

      const styleLabel =
        snap.settings.display_style === "artist"
          ? track.artist
          : snap.settings.display_style === "track"
          ? track.title
          : "Apple Music";
      previewHeader.textContent = `Listening to ${styleLabel}`;
      previewDetails.textContent = track.title;
      previewState.textContent = track.artist;
      previewAlbum.textContent = track.album || "Apple Music";
      previewButton.style.display = snap.settings.show_button && track.track_url ? "inline-flex" : "none";
      previewPill.textContent =
        !snap.settings.enabled
          ? "Disabled"
          : track.is_playing
          ? snap.sync_status
          : "Cleared on Pause";
    } else {
      document.getElementById("playbackPill").textContent = "Idle";
      document.getElementById("metaSourcePill").textContent = "SMTC";
      document.getElementById("trackTitle").textContent = "No active playback";
      document.getElementById("trackArtist").textContent = "Open Apple Music and play a track";
      document.getElementById("trackAlbum").textContent = "";
      if (lastArtworkUrl !== null) {
        lastArtworkUrl = null;
        heroBg.style.backgroundImage = "none";
      }
      setCover(heroCover, null);
      setCover(previewCover, null);
      lastTrackUrl = null;
      openBtn.disabled = true;

      previewHeader.textContent = "Listening to Apple Music";
      previewDetails.textContent = "Nothing playing";
      previewState.textContent = "Start a song to share your status";
      previewAlbum.textContent = "";
      previewButton.style.display = "none";
      previewPill.textContent = "Inactive";
    }

    updateProgress(track);

    // Cache & Logs
    document.getElementById("cacheCount").textContent = String(snap.cache.entry_count);
    document.getElementById("cacheSize").textContent = formatBytes(snap.cache.file_size_bytes);
    document.getElementById("cachePath").textContent = snap.cache.path;

    const logBox = document.getElementById("logBox");
    const nearBottom = logBox.scrollHeight - logBox.scrollTop - logBox.clientHeight < 40;
    logBox.textContent = snap.logs.length ? snap.logs.join("\n") : "No events yet.";
    if (nearBottom) {
      logBox.scrollTop = logBox.scrollHeight;
    }
  }

  window.__onBridgeResponse = function (resp) {
    if (!resp) return;
    if (!resp.ok && resp.error) {
      showToast(resp.error, true);
      return;
    }
    if (resp.snapshot) {
      renderSnapshot(resp.snapshot);
    }
  };

  // Navigation
  document.querySelectorAll(".nav-item").forEach((btn) => {
    btn.addEventListener("click", () => {
      document.querySelectorAll(".nav-item").forEach((b) => b.classList.remove("active"));
      document.querySelectorAll(".view").forEach((v) => v.classList.remove("active"));
      btn.classList.add("active");
      document.getElementById(`view-${btn.dataset.view}`).classList.add("active");
    });
  });

  // Theme controls
  document.getElementById("themeQuickBtn").addEventListener("click", () => {
    const next = document.documentElement.dataset.theme === "dark" ? "light" : "dark";
    applyTheme(next);
    sendAction({ action: "set_theme", theme: next });
  });
  document.querySelectorAll("[data-theme-value]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const theme = btn.dataset.themeValue;
      applyTheme(theme);
      sendAction({ action: "set_theme", theme });
    });
  });

  // Toggles
  function bindEnabledToggle(id) {
    document.getElementById(id).addEventListener("change", (e) => {
      sendAction({ action: "set_enabled", enabled: e.target.checked });
      showToast(e.target.checked ? "Rich Presence enabled" : "Rich Presence disabled");
    });
  }
  bindEnabledToggle("sidebarEnabledToggle");
  bindEnabledToggle("settingsEnabledToggle");

  document.getElementById("autostartToggle").addEventListener("change", (e) => {
    sendAction({ action: "set_autostart", enabled: e.target.checked });
  });

  document.getElementById("showButtonToggle").addEventListener("change", (e) => {
    sendAction({ action: "set_show_button", show_button: e.target.checked });
    showToast("Button preference saved");
  });

  // Display style
  document.querySelectorAll("[data-style-value]").forEach((btn) => {
    btn.addEventListener("click", () => {
      sendAction({ action: "set_display_style", display_style: btn.dataset.styleValue });
      showToast("Status display style updated");
    });
  });

  // Debounce slider
  const debounceRange = document.getElementById("debounceRange");
  debounceRange.addEventListener("input", () => {
    document.getElementById("debounceValue").textContent = `${debounceRange.value}s`;
  });
  debounceRange.addEventListener("change", () => {
    sendAction({ action: "set_debounce_secs", debounce_secs: Number(debounceRange.value) });
    showToast(`Debounce set to ${debounceRange.value}s`);
  });

  // Application ID
  const appIdInput = document.getElementById("appIdInput");
  appIdInput.addEventListener("input", () => {
    appIdDirty = true;
  });
  document.getElementById("saveAppIdBtn").addEventListener("click", () => {
    const val = appIdInput.value.trim();
    appIdDirty = false;
    sendAction({ action: "set_discord_app_id", app_id: val ? val : null });
    showToast("Discord Application ID saved");
  });
  document.getElementById("resetAppIdBtn").addEventListener("click", () => {
    appIdInput.value = "";
    appIdDirty = false;
    sendAction({ action: "set_discord_app_id", app_id: null });
    showToast("Reset to default Application ID");
  });

  // Actions
  document.getElementById("openAppleMusicBtn").addEventListener("click", () => {
    if (lastTrackUrl) {
      sendAction({ action: "open_external_url", url: lastTrackUrl });
    }
  });
  document.getElementById("openCacheBtn").addEventListener("click", () => {
    sendAction({ action: "open_cache_folder" });
  });
  document.getElementById("clearCacheBtn").addEventListener("click", () => {
    sendAction({ action: "clear_cache" });
    showToast("Metadata cache cleared");
  });
  document.getElementById("copyLogsBtn").addEventListener("click", () => {
    const text = document.getElementById("logBox").textContent || "";
    const fallbackCopy = () => {
      const ta = document.createElement("textarea");
      ta.value = text;
      document.body.appendChild(ta);
      ta.select();
      document.execCommand("copy");
      document.body.removeChild(ta);
      showToast("Logs copied to clipboard");
    };
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(
        () => showToast("Logs copied to clipboard"),
        fallbackCopy
      );
    } else {
      fallbackCopy();
    }
  });

  // Initial load + polling
  sendAction({ action: "get_state" });
  setInterval(() => sendAction({ action: "get_state" }), 1000);
  setInterval(() => {
    if (latestSnapshot && latestSnapshot.track && latestSnapshot.track.is_playing) {
      updateProgress(latestSnapshot.track);
    }
  }, 1000);
})();
