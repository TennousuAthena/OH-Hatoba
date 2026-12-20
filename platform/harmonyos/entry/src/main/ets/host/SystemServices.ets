import { common, wantAgent } from '@kit.AbilityKit';
import { notificationManager } from '@kit.NotificationKit';
import { userAuth } from '@kit.UserAuthenticationKit';
import { pasteboard } from '@kit.BasicServicesKit';
import { picker, fileIo as fs, fileUri } from '@kit.CoreFileKit';
import { window } from '@kit.ArkUI';
import { webview } from '@kit.ArkWeb';
import hatoba from 'libhatoba.so';
import { ClipboardAccess } from './ClipboardAccess';
import { BackgroundLease } from './BackgroundLease';

interface NotificationTarget { tab?: string | null; conversation_id?: string | null; host_id?: string | null; }

interface HostArgs {
  background?: string;
  percent?: number;
  text?: string;
  url?: string;
  directory?: boolean;
  defaultName?: string;
  names?: string[];
  uri?: string;
  extensions?: string[];
  title?: string;
  body?: string;
  interactive?: boolean;
  challenge?: number[];
  mask?: number;
  purpose?: string;
  id?: string;
  active?: boolean;
  ready?: boolean;
  target?: NotificationTarget;
}
interface SystemCall { id: number; method: string; args: HostArgs; }
interface NativeStatus { ok: boolean; result?: string; }
interface SystemReply { id: number; ok: boolean; result?: Object | null; }
interface Capabilities {
  localTerminal: boolean;
  serialPort: boolean;
  sshAgent: boolean;
  stdioMcp: boolean;
  desktopCli: boolean;
  tray: boolean;
  updater: boolean;
  folderPicker: boolean;
  externalEditor: boolean;
  systemProxy: boolean;
}
interface ZoomResult { zoom: number; max: number; }
interface OpenedSaveTarget { openedSaveTarget: string; }

function checkSaveName(name: string): void {
  // Match the UTF-8 byte limit used when registering the native descriptor.
  if (typeof name !== 'string' || !name.trim() || name === '.' || name === '..' ||
    /[\\/\x00-\x1f\x7f-\x9f]/.test(name) || name.length > 255 ||
    encodeURIComponent(name).replace(/%[0-9A-F]{2}/g, 'x').length > 255) {
    throw new Error('Invalid document name');
  }
}

function checkSaveUri(uri?: string): string {
  if (typeof uri !== 'string' || !uri.startsWith('file://') || uri.length <= 7 ||
    /[\\\x00]|%00|%2f|%5c|\/(?:\.|%2e){1,2}(?:\/|$)/i.test(uri)) {
    throw new Error('Invalid document URI');
  }
  return uri;
}

function orderedSaveTargets(names: string[], uris: string[]): string[] {
  if (!Array.isArray(uris) || (uris.length && uris.length !== names.length)) {
    throw new Error('Incomplete document selection');
  }
  if (!uris.length) return [];
  // Picker order is not a contract. Map by basename, including unambiguous
  // conflict suffixes, and never guess between multiple renamed files.
  const requested = new Set<string>(names);
  const selected = new Set<string>();
  const targets = new Map<string, string>();
  const returnedNames: string[] = [];
  let renamed: string | undefined;
  for (const uri of uris) {
    const name = new fileUri.FileUri(checkSaveUri(uri)).name;
    checkSaveName(name);
    if (selected.has(name)) throw new Error('Duplicate document selection');
    selected.add(name);
    returnedNames.push(name);
  }
  for (let i = 0; i < uris.length; i++) {
    const uri = uris[i];
    const name = returnedNames[i];
    const spaced = name.replace(/ \([1-9]\d*\)(\.[^.]*)?$/, '$1');
    const compact = name.replace(/\([1-9]\d*\)(\.[^.]*)?$/, '$1');
    let original = name;
    if (requested.has(name)) {
      // An exact match might itself be a renamed sibling whose original
      // basename is missing, e.g. a.txt + a (1).txt -> a (1).txt + a (2).txt.
      if ((requested.has(spaced) && !selected.has(spaced)) ||
        (requested.has(compact) && !selected.has(compact))) throw new Error('Ambiguous document selection');
    } else {
      // "a (1).log" could originate from either "a.log" or "a .log".
      if (requested.has(spaced) && requested.has(compact)) throw new Error('Ambiguous numbered name');
      original = requested.has(spaced) ? spaced : compact;
    }
    if (requested.has(original)) {
      if (targets.has(original)) throw new Error('Conflicting document names');
      targets.set(original, uri);
    } else {
      if (renamed !== undefined) throw new Error('Ambiguous document selection');
      renamed = uri;
    }
  }
  return names.map((name: string) => {
    const uri = targets.get(name) ?? renamed;
    if (!uri) throw new Error('Missing document selection');
    return uri;
  });
}

/** Runs only in ArkTS. Native system requests use a separate queue from Web messages. */
export class SystemServices {
  private static notificationId: number = 10;
  private static zoomSteps: number[] = [67, 75, 80, 90, 100, 110, 125, 150, 175, 200];
  private webview?: webview.WebviewController;
  private zoom: number = 100;
  private context: common.UIAbilityContext;
  private current: () => boolean;
  private pickerBusy: boolean = false;
  private diagnostics: boolean;
  private cancelPrompt?: () => void;

  constructor(context: common.UIAbilityContext, current: () => boolean, diagnostics: boolean) {
    this.context = context;
    this.current = current;
    this.diagnostics = diagnostics;
  }

  // Wire bits shared with the native HUKS key policy. UserAuthType uses different values.
  static authMask(): number {
    if (!canIUse('SystemCapability.UserIAM.UserAuth.Core') || !canIUse('SystemCapability.Security.Huks.Core') ||
      !canIUse('SystemCapability.Security.Huks.Extension')) return 0;
    let mask = 0;
    try {
      userAuth.getAvailableStatus(userAuth.UserAuthType.FINGERPRINT, userAuth.AuthTrustLevel.ATL2);
      mask |= 1;
    } catch (_) {}
    try {
      userAuth.getAvailableStatus(userAuth.UserAuthType.FACE, userAuth.AuthTrustLevel.ATL2);
      mask |= 2;
    } catch (_) {}
    return mask;
  }

  cancelAuthentication(): void { this.cancelPrompt?.(); }

  setWebview(controller: webview.WebviewController): void { this.webview = controller; }

  async process(encoded: string): Promise<string> {
    let id: number = 0;
    try {
      const call: SystemCall = JSON.parse(encoded) as SystemCall;
      id = call.id;
      if (!this.current()) throw new Error('Native page changed');
      const result = await this.invoke(call.method, call.args);
      const reply: SystemReply = { id: id, ok: true, result: result };
      try {
        return JSON.stringify(reply);
      } finally {
        if (call.method === 'biometric_auth') (result as number[]).fill(0);
      }
    } catch (_) {
      const reply: SystemReply = { id: id, ok: false };
      return JSON.stringify(reply);
    }
  }

  private async invoke(method: string, args: HostArgs): Promise<Object | null> {
    switch (method) {
      case 'capabilities': {
        const result: Capabilities = {
          localTerminal: false, serialPort: false, sshAgent: false, stdioMcp: false, desktopCli: false,
          tray: false, updater: false, externalEditor: false, systemProxy: false,
          folderPicker: canIUse('SystemCapability.FileManagement.UserFileService.FolderSelection')
        };
        return result;
      }
      case 'window_surface': {
        const background = args.background ?? '';
        if (!/^#[0-9A-F]{6}$/i.test(background)) throw new Error('Invalid window background');
        const mainWindow = await window.getLastWindow(this.context);
        if (!this.current()) throw new Error('Native page changed');
        const value = parseInt(background.slice(1), 16);
        const luminance = (value >> 16) * 299 + ((value >> 8) & 255) * 587 + (value & 255) * 114;
        const foreground = luminance >= 128000 ? '#000000' : '#FFFFFF';
        mainWindow.setWindowBackgroundColor(background);
        AppStorage.setOrCreate('OH_HATOBA_BACKGROUND', background);
        AppStorage.setOrCreate('OH_HATOBA_FOREGROUND', foreground);
        // Gesture navigation uses the window background; this also covers three-button mode.
        try { await mainWindow.setWindowSystemBarProperties({ navigationBarColor: background, navigationBarContentColor: foreground }); } catch (_) {}
        return background;
      }
      case 'window_zoom': return this.zoomTo(args.percent);
      case 'clipboard_write': {
        if (typeof args.text !== 'string' || args.text.length > 1048576) throw new Error('Invalid clipboard text');
        await pasteboard.getSystemPasteboard().setData(pasteboard.createData(pasteboard.MIMETYPE_TEXT_PLAIN, args.text));
        return null;
      }
      case 'clipboard_read': {
        if (args?.interactive) return ClipboardAccess.request(this.current);
        const data = await pasteboard.getSystemPasteboard().getData();
        const text = data.getPrimaryText();
        if (text.length > 1048576) throw new Error('Clipboard is too large');
        return text;
      }
      case 'biometric_types': return this.diagnostics ? 0 : SystemServices.authMask();
      case 'biometric_auth': return this.authenticate(args);
      case 'notification_permission': await notificationManager.requestEnableNotification(this.context); return null;
      case 'notifications_ready': AppStorage.setOrCreate('OH_HATOBA_NOTIFICATIONS_READY', args.ready === true); return null;
      case 'transfer_active': {
        if (!args.id || args.id.length > 128) throw new Error('Invalid transfer');
        await BackgroundLease.transfer(this.context, args.id, args.active === true); return null;
      }
      case 'notification_show': {
        if (!(await notificationManager.isNotificationEnabled())) return null;
        const target = JSON.stringify(args.target ?? {});
        if (target.length > 1024) throw new Error('Invalid notification target');
        const id = ++SystemServices.notificationId;
        const agent = await wantAgent.getWantAgent({ wants: [{ bundleName: 'moe.kiwi.ohhatoba', abilityName: 'EntryAbility', parameters: { 'ohhatoba.notification': target } }], actionType: wantAgent.OperationType.START_ABILITY, requestCode: id, actionFlags: [wantAgent.WantAgentFlags.UPDATE_PRESENT_FLAG] });
        await notificationManager.publish({ id: id, wantAgent: agent, content: { notificationContentType: notificationManager.ContentType.NOTIFICATION_CONTENT_BASIC_TEXT, normal: { title: (args.title ?? '').slice(0, 200), text: (args.body ?? '').slice(0, 1000) } } });
        return null;
      }
      case 'open_url': {
        const url = args.url ?? '';
        if (url.length > 8192 || !/^https?:\/\/[^\/?#\s@]+([\/?#]|$)/i.test(url)) throw new Error('Invalid external URL');
        if (args.purpose === 'authentication') BackgroundLease.authentication();
        await this.context.openLink(url);
        return null;
      }
      case 'window_focused': return AppStorage.get<boolean>('OH_HATOBA_FOCUSED') ?? true;
      case 'pick_open_path': {
        const selected = await this.open(args, false);
        return selected.length ? selected[0] : null;
      }
      case 'pick_open_files': return this.open(args, true);
      case 'pick_save_path': return this.save(args);
      // Only Rust sees the selected URIs. It requests a descriptor after the
      // transfer finishes and can reclaim a late grant by its reply type.
      case 'pick_save_files': return this.saveFiles(args.names);
      case 'open_save_target': {
        const target: OpenedSaveTarget = { openedSaveTarget: this.register(checkSaveUri(args.uri), true) };
        return target;
      }
      case 'app_quit': await this.context.terminateSelf(); return null;
      default: throw new Error('Unsupported native service');
    }
  }

  private zoomTo(percent?: number): ZoomResult {
    if (!this.webview) throw new Error('Web view unavailable');
    const requested = Number.isInteger(percent) && percent !== undefined ? percent : 100;
    if (requested < 1 || requested > 10000) throw new Error('Invalid zoom');
    const target = SystemServices.zoomSteps.reduce((nearest: number, step: number) =>
      Math.abs(step - requested) < Math.abs(nearest - requested) ? step : nearest, 100);
    const current = AppStorage.get<number>('OH_HATOBA_ZOOM') ?? this.zoom;
    if (!Number.isFinite(current) || current <= 0) throw new Error('Invalid current zoom');
    this.webview.zoom(target / current);
    this.zoom = target;
    AppStorage.setOrCreate('OH_HATOBA_ZOOM', target);
    return { zoom: target, max: SystemServices.zoomSteps[SystemServices.zoomSteps.length - 1] };
  }

  private async authenticate(args: HostArgs): Promise<number[]> {
    if (this.diagnostics || this.cancelPrompt) throw new Error('Authentication unavailable');
    if (!Array.isArray(args.challenge) || args.challenge.length !== 32 ||
      !args.challenge.every((n: number) => Number.isInteger(n) && n >= 0 && n <= 255)) {
      throw new Error('Invalid authentication challenge');
    }
    if (args.mask !== 1 && args.mask !== 2 && args.mask !== 3) throw new Error('Invalid biometric policy');
    const mask = args.mask & SystemServices.authMask();
    const types: userAuth.UserAuthType[] = [];
    if (mask & 1) types.push(userAuth.UserAuthType.FINGERPRINT);
    if (mask & 2) types.push(userAuth.UserAuthType.FACE);
    if (!types.length) throw new Error('Biometrics unavailable');
    // Use the system modal on both tablet and 2in1. With two biometrics the widget
    // supports a custom return action (API 18+) instead of a device PIN fallback.
    const widget: userAuth.WidgetParam = { title: '解锁 Hatoba 保险库' };
    if (types.length === 2) widget.navigationButtonText = '返回 Hatoba';
    const auth = userAuth.getUserAuthInstance({
      challenge: new Uint8Array(args.challenge), authType: types, authTrustLevel: userAuth.AuthTrustLevel.ATL2
    }, widget);
    return new Promise<number[]>((resolve, reject) => {
      let settled = false;
      let timer = -1;
      const finish = (result?: userAuth.UserAuthResult): void => {
        const token = result?.token;
        if (settled) { token?.fill(0); return; }
        settled = true;
        this.cancelPrompt = undefined;
        clearTimeout(timer);
        try { auth.off('result'); } catch (_) {}
        if (!result) {
          try { auth.cancel(); } catch (_) {}
        }
        if (this.current() && result && result.result === userAuth.UserAuthResultCode.SUCCESS &&
          result.authType !== undefined && types.includes(result.authType) && token && token.length > 0 && token.length <= 1024) {
          resolve(Array.from(token));
        } else { reject(new Error('Authentication cancelled or unavailable')); }
        token?.fill(0);
      };
      this.cancelPrompt = () => finish();
      timer = setTimeout(() => finish(), 90000);
      try {
        auth.on('result', { onResult: (result: userAuth.UserAuthResult) => finish(result) });
        auth.start();
      } catch (_) { finish(); }
    });
  }

  // Web File API receives only URIs explicitly selected by the user, never sandbox paths.
  async selectForWeb(multiple: boolean): Promise<string[]> {
    if (!this.current() || this.pickerBusy) return [];
    this.pickerBusy = true;
    try {
      const options = new picker.DocumentSelectOptions(); options.maxSelectNumber = multiple ? 64 : 1;
      const uris = await new picker.DocumentViewPicker(this.context).select(options);
      return this.current() ? uris : [];
    } catch (_) { return []; } finally { this.pickerBusy = false; }
  }

  private filters(extensions?: string[]): string[] {
    if (!extensions?.length) return [];
    const valid = extensions.filter((extension: string) => /^[A-Za-z0-9]{1,16}$/.test(extension)).slice(0, 5);
    return valid.length ? [`Files|${valid.map((extension: string) => `.${extension}`).join(',')}`] : [];
  }

  private register(uri: string, write: boolean): string {
    if (!this.current()) throw new Error('Native page changed');
    const name = new fileUri.FileUri(uri).name;
    const file = fs.openSync(uri, write ? fs.OpenMode.WRITE_ONLY : fs.OpenMode.READ_ONLY);
    try {
      const result: NativeStatus = JSON.parse(hatoba.grant(file.fd, name, write)) as NativeStatus;
      if (!result.ok || !result.result) throw new Error('Document grant failed');
      return result.result;
    } finally { fs.closeSync(file.fd); }
  }

  private async open(args: HostArgs, multiple: boolean): Promise<string[]> {
    if (this.pickerBusy) throw new Error('Document picker is already open');
    this.pickerBusy = true;
    try {
    if (args.directory && !canIUse('SystemCapability.FileManagement.UserFileService.FolderSelection')) throw new Error('Folder selection unavailable');
    const options = new picker.DocumentSelectOptions();
    options.maxSelectNumber = multiple ? 64 : 1;
    if (args.directory) options.selectMode = picker.DocumentSelectMode.FOLDER;
    const filters = this.filters(args.extensions);
    if (filters.length) options.fileSuffixFilters = filters;
    const uris = await new picker.DocumentViewPicker(this.context).select(options);
    return uris.map((uri: string) => this.register(uri, false));
    } finally { this.pickerBusy = false; }
  }

  private async saveFiles(names?: string[]): Promise<string[]> {
    if (this.pickerBusy) throw new Error('Document picker is already open');
    if (!Array.isArray(names) || !names.length || names.length > 500 || new Set<string>(names).size !== names.length) {
      throw new Error('Invalid document selection');
    }
    names.forEach(checkSaveName);
    this.pickerBusy = true;
    try {
      const options = new picker.DocumentSaveOptions();
      options.newFileNames = names.slice();
      const uris = await new picker.DocumentViewPicker(this.context).save(options);
      if (!this.current()) throw new Error('Native page changed');
      return orderedSaveTargets(names, uris);
    } finally { this.pickerBusy = false; }
  }

  private async save(args: HostArgs): Promise<string | null> {
    if (this.pickerBusy) throw new Error('Document picker is already open');
    this.pickerBusy = true;
    try {
    const name = (args.defaultName ?? 'export.txt').split(/[\\/]/).pop() ?? 'export.txt';
    if (!name || name.length > 255 || name === '.' || name === '..') throw new Error('Invalid suggested filename');
    const options = new picker.DocumentSaveOptions();
    options.newFileNames = [name];
    const filters = this.filters(args.extensions);
    if (filters.length) options.fileSuffixChoices = filters;
    const uris = await new picker.DocumentViewPicker(this.context).save(options);
    return uris.length ? this.register(uris[0], true) : null;
    } finally { this.pickerBusy = false; }
  }
}
