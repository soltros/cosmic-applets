imports.gi.versions.Gtk = '4.0';
imports.gi.versions.WebKit = '6.0';

const { Gtk, WebKit } = imports.gi;
const service = ARGV[0] === 'gemini' ? 'gemini' : 'chatgpt';
const config = service === 'gemini'
    ? { title: 'Gemini', id: 'io.github.soltros.CosmicGemini.Web', icon: 'gemini', url: 'https://gemini.google.com/' }
    : { title: 'ChatGPT', id: 'io.github.soltros.CosmicChatGPT.Web', icon: 'internet-web-browser', url: 'https://chatgpt.com/' };

const app = new Gtk.Application({ application_id: config.id });
app.connect('activate', () => {
    const window = new Gtk.ApplicationWindow({
        application: app,
        title: config.title,
        icon_name: config.icon,
        default_width: 1120,
        default_height: 820,
    });
    const webview = new WebKit.WebView();
    webview.load_uri(config.url);
    window.set_child(webview);
    window.present();
});
app.run([]);
