'use strict';
const byId = id => document.getElementById(id);
const send = data => chrome.webview.postMessage(data);
const widget = byId('widget'), author = byId('author'), media = byId('media');
const avatar = byId('avatar'), osd = byId('osd');
let id, volume, player, captions, osdTimer, api;

function bounds() {
    if (!author.classList.contains('active')) return;
    const rect = author.getBoundingClientRect();
    send({ id, event: 'bounds', x: rect.right + 8, y: rect.top + rect.height / 2 - 16 });
}
const observer = new ResizeObserver(bounds);
observer.observe(author);
observer.observe(widget);
window.addEventListener('resize', bounds);

function clear() {
    clearInterval(captions);
    try { player?.destroy(); } catch { /* L’iframe peut avoir été fermée par le lecteur. */ }
    player = null;
    const video = media.querySelector('video,audio');
    if (video) {
        video.pause();
        video.removeAttribute('src');
        video.load();
    }
    media.replaceChildren();
    avatar.removeAttribute('src');
    avatar.hidden = true;
    author.classList.remove('active');
    widget.hidden = true;
    byId('text').textContent = byId('name').textContent = '';
}

function youtubeApi() {
    if (window.YT?.Player) return Promise.resolve(YT);
    if (!api) api = new Promise((resolve, reject) => {
        const script = document.createElement('script');
        const timer = setTimeout(() => script.onerror(), 15000);
        window.onYouTubeIframeAPIReady = () => { clearTimeout(timer); resolve(YT); };
        script.onerror = () => { clearTimeout(timer); script.remove(); api = null; reject(); };
        script.src = 'https://www.youtube.com/iframe_api';
        document.head.append(script);
    });
    return api;
}

async function play(source, token) {
    const report = (event, code) => send({ id: token, event, code });
    const fail = () => report('error');
    if (source.YouTube) {
        const yt = await youtubeApi();
        if (token !== id) return;
        const mount = document.createElement('div');
        media.append(mount);
        const disableCaptions = ({ target }) => {
            if (token !== id) return;
            try {
                const track = target.getOption?.('captions', 'track');
                if (track && !Object.keys(track).length) return;
                if (target.getOptions?.()?.includes('captions')) target.unloadModule?.('captions');
            } catch { /* L'API facultative de sous-titres dépend du lecteur. */ }
        };
        player = new yt.Player(mount, {
            host: 'https://www.youtube-nocookie.com',
            videoId: source.YouTube.id,
            playerVars: { start: source.YouTube.start, origin: location.origin, playsinline: 1 },
            events: {
                onReady: e => {
                    if (token !== id) return;
                    disableCaptions(e);
                    clearInterval(captions);
                    captions = setInterval(() => disableCaptions(e), 500);
                    e.target.setVolume(Math.round(volume * 100));
                    e.target.playVideo();
                },
                onStateChange: e => {
                    if (e.data === yt.PlayerState.ENDED) report('ended');
                    if (e.data === yt.PlayerState.PLAYING) report('playing');
                    if ([yt.PlayerState.BUFFERING, yt.PlayerState.PAUSED].includes(e.data)) report('waiting');
                },
                onApiChange: disableCaptions,
                onAutoplayBlocked: () => report('blocked'),
                onError: e => report('error', e.data)
            }
        });
        player.getIframe().setAttribute('allow', 'autoplay; encrypted-media; fullscreen');
    } else if (source.Video || source.Audio) {
        const video = document.createElement(source.Audio ? 'audio' : 'video');
        video.volume = volume;
        video.playsInline = true;
        video.onerror = fail;
        video.onended = () => report('ended');
        video.onplaying = () => report('playing');
        video.onpause = () => { if (!video.ended) report('waiting'); };
        video.onwaiting = () => report('waiting');
        video.onstalled = () => { if (video.readyState < 3) report('waiting'); };
        video.src = source.Video || source.Audio;
        media.append(video);
        await video.play();
    } else {
        const image = new Image();
        image.alt = '';
        image.onerror = fail;
        image.onload = () => report('loaded');
        image.src = source.Image;
        media.append(image);
    }
}

chrome.webview.addEventListener('message', ({ data }) => {
    if (data.ping) send('pong');
    if (data.frameFailed && media.querySelector('iframe')) send({ id, event: 'error' });
    if ('show' in data) {
        id = data.id;
        clear();
        if (!data.show) return;
    }
    if (data.settings) {
        volume = data.settings.volume;
        const [y, x] = data.corner.split(' ');
        document.documentElement.style.setProperty('--scale', data.settings.scale);
        widget.style.cssText = '--corner:' + data.corner + ';' + y + ':10px;' + x + ':10px;text-align:' + x +
            ';align-items:' + (x === 'right' ? 'flex-end' : 'flex-start');
        media.style.cssText = '--ratio:' + data.ratio + ';--min:' + data.min + 'px;--max:' + data.max + 'px';
        const video = media.querySelector('video,audio');
        if (video) video.volume = volume;
        if (player) {
            try { player.setVolume?.(Math.round(volume * 100)); }
            catch { send({ id, event: 'error' }); }
        }
        bounds();
    }
    if (data.osd) {
        byId('label').textContent = data.osd;
        byId('bar').hidden = data.level == null;
        byId('bar').style.setProperty('--level', data.level + '%');
        osd.hidden = false;
        clearTimeout(osdTimer);
        osdTimer = setTimeout(() => osd.hidden = true, 2000);
    }
    if (data.show) {
        byId('name').textContent = data.show.author;
        byId('text').textContent = data.show.text;
        if (data.show.avatar) {
            avatar.onerror = () => avatar.hidden = true;
            avatar.src = data.show.avatar;
            avatar.hidden = false;
        }
        author.classList.toggle('active', data.active);
        // Un son seul se joue dans un cadre masqué.
        widget.hidden = !!data.sound;
        bounds();
    }
    if (data.source && data.id === id) {
        play(data.source, id).catch(() => send({ id: data.id, event: 'error' }));
    }
});
send('ready');
