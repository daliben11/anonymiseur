// Autotest de l'appli. Injecté par la fenêtre dans le build `autotest` seulement.
// Il clique dans la vraie interface et lit ce qu'elle affiche. Il ne connaît pas app.js.
// Il ne remplace pas un vrai glisser-déposer ni les dialogues natifs : ils demandent un geste humain.
(() => {
  // requestAnimationFrame s'arrête dans une fenêtre cachée, et pdf.js l'utilise : une minuterie le remplace ici.
  window.requestAnimationFrame = (f) => setTimeout(() => f(performance.now()), 16);
  window.cancelAnimationFrame = (n) => clearTimeout(n);
  const invoke = (c, a) => window.__TAURI_INTERNALS__.invoke(c, a);
  const $ = (s) => document.querySelector(s);
  const $$ = (s) => [...document.querySelectorAll(s)];
  const pause = (ms) => new Promise((r) => setTimeout(r, ms));
  const rapport = { etapes: [], documents: [], erreurs: [] };
  const noter = (nom, ok, detail) => {
    rapport.etapes.push({ nom, ok: !!ok, detail });
    invoke('autotest_rapport', { etape: `${(performance.now() / 1000).toFixed(1)} s ${ok ? 'OK' : 'KO'} ${nom}` });
  };
  const violations = [];
  document.addEventListener('securitypolicyviolation', (e) => violations.push(`${e.violatedDirective} ${e.blockedURI}`));
  window.addEventListener('error', (e) => rapport.erreurs.push(String(e.message)));
  window.addEventListener('unhandledrejection', (e) => rapport.erreurs.push(`promesse : ${e.reason && e.reason.stack ? e.reason.stack : e.reason}`));

  async function attendre(quoi, f, ms = 25000) {
    const fin = Date.now() + ms;
    for (;;) {
      const v = await f();
      if (v) return v;
      if (Date.now() > fin) throw new Error(`délai dépassé : ${quoi} · statut « ${$('#statut').textContent} »`);
      await pause(60);
    }
  }
  const general = () => invoke('etat_general');
  const docDe = async (nom) => (await general()).docs.find((d) => d.nom === nom);
  const repos = () => attendre('file au repos', async () => (await general()).docs.every((d) => !d.occupe && !['en_attente', 'analyse'].includes(d.etat)), 60000);
  const ligneFile = (id) => $(`#liste li[data-id="${id}"]`);
  const valeur = (texte) => $$('#liste-det .valeur[data-cle]').find((v) => v.querySelector('.texte').textContent === texte);
  /** Attend que la vue de droite montre la dernière révision. */
  const apresAJour = async (id) => {
    // Seulement ce document : un réglage traite d'abord le document affiché, puis le reste de la file.
    await attendre('document au repos', async () => {
      const d = (await general()).docs.find((x) => x.id === id);
      return !d.occupe && !['en_attente', 'analyse'].includes(d.etat);
    }, 40000);
    await attendre('vue après à jour', async () => $('#vue-apres').dataset.revision === String((await general()).docs.find((d) => d.id === id).revision_apercu));
    await pause(150);
  };
  /** Part de pixels sombres d'une page : prouve que la page n'est pas vide. */
  const encre = (canvas) => {
    const { data } = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height);
    let n = 0;
    for (let i = 0; i < data.length; i += 16) if (data[i] + data[i + 1] + data[i + 2] < 600) n++;
    return +(n / (data.length / 16)).toFixed(4);
  };
  const ouvrir = async (id) => {
    ligneFile(id).querySelector('.ligne').click();
    await attendre('ligne choisie', () => ligneFile(id).classList.contains('choisi'));
    await apresAJour(id);
  };
  /** Pixels sous les boîtes d'une valeur, à droite : ils doivent changer si la valeur est retirée. */
  const empreinte = (cle) => {
    const b = $$('#vue-avant .boite').find((x) => x.dataset.cle === cle);
    if (!b) return null;
    const page = b.closest('.page').dataset.page;
    const canvas = $(`#vue-apres .page[data-page="${page}"] canvas`);
    const f = (s) => parseFloat(b.style[s]) / 100;
    const { data } = canvas.getContext('2d').getImageData(f('left') * canvas.width, f('top') * canvas.height, Math.max(1, f('width') * canvas.width), Math.max(1, f('height') * canvas.height));
    let somme = 0;
    for (let i = 0; i < data.length; i += 4) somme = (somme * 31 + data[i]) >>> 0;
    return somme;
  };

  async function derouler() {
    const cfg = await invoke('autotest_config');
    await attendre('interface prête', () => document.documentElement.dataset.pret === 'oui');
    await attendre('moteur prêt', async () => (await general()).moteur.etat === 'pret');
    rapport.moteur = (await general()).moteur;
    noter('modèle et OCR chargés', rapport.moteur.modele && rapport.moteur.ocr && !rapport.moteur.avertissement);
    await invoke('autotest_rapport', { image: '1-accueil' });

    const bilan = await invoke('autotest_ingerer');
    const t0 = performance.now();
    await attendre('file remplie', () => $$('#liste li').length === bilan.ajoutes);
    noter('import du dossier, file remplie', bilan.ajoutes > 0, bilan);
    const doublons = await invoke('autotest_ingerer');
    noter('doublons refusés', doublons.ajoutes === 0 && doublons.doublons === bilan.ajoutes);
    // L'interface répond pendant l'analyse : le plus long trou entre deux images reste court.
    let trou = 0;
    let derniere = performance.now();
    let mesurer = true;
    const boucle = () => { const t = performance.now(); trou = Math.max(trou, t - derniere); derniere = t; if (mesurer) requestAnimationFrame(boucle); };
    requestAnimationFrame(boucle);
    await repos();
    mesurer = false;
    // Fenêtre cachée : WebKit limite les minuteries à une par seconde, la mesure n'a pas de sens.
    const cachee = document.visibilityState !== 'visible';
    noter(cachee ? "interface fluide : NON MESURÉ (fenêtre cachée)" : "interface fluide pendant l'analyse", cachee || trou < 500, { trou_max_ms: Math.round(trou), analyse_totale_s: +((performance.now() - t0) / 1000).toFixed(1) });

    // Endurance : ouvre chaque document plusieurs fois et compte les pages qui ne se dessinent pas.
    if (cfg.tours) {
      const pannes = [];
      for (let tour = 1; tour <= cfg.tours; tour++) {
        for (const d of (await general()).docs) {
          await ouvrir(d.id);
          for (const p of [...$$('#vue-avant .page'), ...$$('#vue-apres .page')]) {
            const nom = `tour ${tour}, ${d.nom}, ${p.closest('.vue').id}, page ${p.dataset.page}`;
            p.scrollIntoView({ behavior: 'instant' });
            try { await attendre(nom, () => p.dataset.rendu === 'oui', 4000); } catch {
              pannes.push(`${nom} : visible=${document.visibilityState} focus=${document.hasFocus()} rendu=${p.dataset.rendu} attache=${p.isConnected} boite=${JSON.stringify(p.getBoundingClientRect())}`);
              invoke('autotest_rapport', { etape: pannes[pannes.length - 1] });
            }
          }
        }
      }
      noter(`endurance : ${cfg.tours} tours sans page vide`, pannes.length === 0, pannes);
      return;
    }

    for (const d of (await general()).docs) {
      const r = { nom: d.nom, etat: d.etat, message: d.message, proposees: d.proposees };
      await ouvrir(d.id);
      r.lignes = $$('#liste-det .valeur[data-cle]').length;
      r.marques = new Set($$('#vue-avant [data-cle]').map((m) => m.dataset.cle)).size;
      r.alerte = $('#alerte-doc').textContent;
      if (d.format === 'pdf') {
        for (const v of ['#vue-avant', '#vue-apres']) {
          for (const p of $$(`${v} .page`)) { p.scrollIntoView({ behavior: 'instant' }); await attendre('page dessinée', () => p.dataset.rendu); }
        }
        r.encre_avant = $$('#vue-avant canvas').map(encre);
        r.encre_apres = $$('#vue-apres canvas').map(encre);
        r.rendu = r.encre_avant.length === r.encre_apres.length && [...r.encre_avant, ...r.encre_apres].every((e) => e > 0.001);
      } else {
        const texte = $$('#vue-apres section.docx').map((s) => s.textContent).join('\n');
        r.fuites = $$('#liste-det .valeur[data-cle] .texte').map((t) => t.textContent).filter((t) => t.length > 4 && texte.includes(t));
        r.caracteres = texte.length;
        r.rendu = texte.length > 100;
      }
      rapport.documents.push(r);
      $('#vue-avant').scrollTop = 0;
      await pause(150);
      await invoke('autotest_rapport', { image: `2-${d.nom}` });
    }
    noter('chaque document est rendu des deux côtés', rapport.documents.every((r) => r.rendu));
    // classeur-incorpore.docx : ses valeurs sont dans une zone de texte que docx-preview n'affiche pas.
    noter('des marques sont posées sur chaque original', rapport.documents.every((r) => r.marques > 0 || r.nom === 'classeur-incorpore.docx'), rapport.documents.map((r) => `${r.nom} : ${r.marques}/${r.lignes}`));
    noter('DOCX : aucune valeur retirée visible à droite', rapport.documents.every((r) => !r.fuites || !r.fuites.length));

    // Décocher une valeur change le fichier produit, puis recocher le remet.
    const pdf = await docDe('facture.pdf');
    if (pdf) {
      await ouvrir(pdf.id);
      // Un téléphone : aucune autre valeur du document ne le contient.
      const cle = $$('#liste-det .valeur[data-cle]').find((v) => v.dataset.cle.startsWith('TEL:')).dataset.cle;
      const coche = () => $$('#liste-det .valeur[data-cle]').find((v) => v.dataset.cle === cle).querySelector('input');
      const pageVue = () => attendre('page 1 dessinée', () => $('#vue-apres .page').dataset.rendu);
      await pageVue();
      const a = empreinte(cle);
      coche().click();
      await pause(200); await apresAJour(pdf.id); await pageVue();
      const b = empreinte(cle);
      coche().click();
      await pause(200); await apresAJour(pdf.id); await pageVue();
      const c = empreinte(cle);
      noter('décocher puis recocher change le fichier produit', a !== b && a === c, { a, b, c });
    }

    // Terme ajouté, terme gardé, catégorie, profil.
    const docx = await docDe('courrier-rh.docx');
    if (docx) {
      await ouvrir(docx.id);
      const mot = $('#vue-apres section.docx').textContent.match(/\b[a-zà-ÿ]{8,}\b/)[0];
      $('#champ-terme').value = mot;
      $('#form-terme').requestSubmit();
      await pause(200); await apresAJour(docx.id);
      noter('un terme ajouté disparaît à droite', !$('#vue-apres').textContent.includes(mot), mot);
      $('#termes .caviarder button').click();
      await pause(200); await apresAJour(docx.id);
      noter('un terme retiré de la liste revient', $('#vue-apres').textContent.includes(mot));
      // Un matricule : aucune autre valeur ne le contient.
      const cible = $('#liste-det .valeur[data-cle^="MATRICULE:"] .texte').textContent;
      valeur(cible).querySelector('.garder').click();
      await pause(200); await apresAJour(docx.id);
      noter('« Garder » laisse le terme lisible', $('#vue-apres').textContent.includes(cible));
      $('#termes .garder button').click();
      await pause(200); await apresAJour(docx.id);
      $('#champ-terme').value = 'a';
      $('#form-terme').requestSubmit();
      await pause(300);
      noter('un terme trop court est refusé', !$('#erreur-terme').hidden, $('#erreur-terme').textContent);
    }
    // Sélection à la souris, avec le zoom : page, mots et boîtes suivent la même échelle.
    const souris = (type, el, x, y, boutons) => el.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, button: 0, buttons: boutons, clientX: x, clientY: y }));
    const manuels = () => $$('#liste-det .manuels .valeur');
    for (const nom of ['facture.pdf', 'bulletin-paie-scan.pdf']) {
      const d = await docDe(nom);
      if (!d) { noter(`sélection : ${nom} absent du jeu de test`, false); continue; }
      await ouvrir(d.id);
      const page = $('#vue-avant .page');
      const l0 = page.clientWidth;
      const c0 = $('#vue-avant canvas').width;
      for (let i = 0; i < 3; i++) $('#zoom-plus').click();
      const l1 = page.clientWidth;
      await attendre('page redessinée plus fine', () => $('#vue-avant canvas').width >= Math.floor(l1 * devicePixelRatio) - 2);
      const memes = Math.abs($('#vue-apres .page').clientWidth - l1) < 2;
      noter(`zoom à 200 % des deux côtés : ${nom}`, Math.abs(l1 / l0 - 2) < 0.03 && memes && $('#zoom-valeur').textContent === '200 %', { l0, l1, c0, c1: $('#vue-avant canvas').width });
      const mots = (await invoke('mots', { id: d.id })).filter((m) => m.page === 1);
      const pris = new Set($$('#vue-avant .boite').map((b) => b.dataset.cle));
      // Un mot loin de toute boîte : l'outil ne l'a pas proposé.
      page.scrollIntoView({ behavior: 'instant' });
      let fait = null;
      const r = page.getBoundingClientRect();
      const libre = (x, y) => !$$('#vue-avant .page:first-child .boite').some((b) => { const q = b.getBoundingClientRect(); return x > q.left - 12 && x < q.right + 12 && y > q.top - 6 && y < q.bottom + 6; });
      const ratio = page.style.aspectRatio.split('/').map(Number);
      for (const m of mots.filter((x) => x.fin - x.debut >= 6)) {
        const xs = m.quad.points.map((q) => q.x); const ys = m.quad.points.map((q) => q.y);
        const px = (x) => r.left + (x / ratio[0]) * r.width; const py = (y) => r.top + (1 - y / ratio[1]) * r.height;
        const [x0, x1, y] = [px(Math.min(...xs)) + 2, px(Math.max(...xs)) - 2, py((Math.min(...ys) + Math.max(...ys)) / 2)];
        if (!libre((x0 + x1) / 2, y)) continue;
        souris('pointerdown', page, x0, y, 1); souris('pointermove', page, x1, y, 1); souris('pointerup', page, x1, y, 0);
        fait = { x0, x1, y };
        break;
      }
      $('#vue-avant .choix')?.scrollIntoView({ block: 'center', behavior: 'instant' });
      await pause(150);
      const bulle = $('#bulle').getBoundingClientRect();
      const v = $('#vue-avant').getBoundingClientRect();
      noter(`la bulle suit le texte sélectionné : ${nom}`, fait && !$('#bulle').hidden && bulle.left >= v.left && bulle.right <= v.right && bulle.bottom <= v.bottom, fait);
      await invoke('autotest_rapport', { image: `5-selection-${nom}` });
      $('#btn-bulle').click();
      await attendre('ajout dans la liste', () => manuels().length === 1);
      await apresAJour(d.id);
      const cle = manuels()[0].dataset.cle;
      const texte = manuels()[0].querySelector('.texte').textContent;
      await attendre('page redessinée', () => $('#vue-apres .page').dataset.rendu);
      const b = $$('#vue-avant .boite').find((x) => x.dataset.cle === cle);
      const place = b && b.getBoundingClientRect();
      const rp = page.getBoundingClientRect();
      const bonne = place && Math.abs(place.left - rp.left - (fait.x0 - r.left)) < 12 && Math.abs((place.top + place.bottom) / 2 - rp.top - (fait.y - r.top)) < 12;
      await pause(300);
      const retire = empreinte(cle);
      noter(`le texte sélectionné est surligné au bon endroit : ${nom}`, bonne && !pris.has(cle), texte);
      noter(`la bulle se ferme, le document reste exportable : ${nom}`, $('#bulle').hidden && (await docDe(nom)).etat === 'a_relire');
      await invoke('autotest_rapport', { image: `6-ajoute-${nom}` });
      const bs = { left: b.style.left, top: b.style.top, width: b.style.width, height: b.style.height };
      manuels()[0].querySelector('.annuler').click();
      await attendre('ajout annulé', () => manuels().length === 0);
      await apresAJour(d.id);
      await attendre('page redessinée', () => $('#vue-apres .page').dataset.rendu);
      await pause(300);
      const temoin = document.createElement('div'); temoin.className = 'boite'; temoin.dataset.cle = 'temoin'; Object.assign(temoin.style, bs);
      $('#vue-avant .page .calque').append(temoin);
      noter(`« Caviarder » puis « Annuler » changent le fichier produit : ${nom}`, retire !== empreinte('temoin'));
      temoin.remove();
      // Rectangle : une zone qui a de l'encre et aucune boîte n'est pas nécessaire, on prend le haut de la page.
      $('#btn-rectangle').click();
      const rr = page.getBoundingClientRect();
      const fr = { x: 0.1, y: 0.1, l: 0.2, h: 0.06 };
      const [ax, ay] = [rr.left + fr.x * rr.width, rr.top + fr.y * rr.height];
      souris('pointerdown', page, ax, ay, 1);
      souris('pointermove', page, ax + fr.l * rr.width, ay + fr.h * rr.height, 1);
      souris('pointerup', page, ax + fr.l * rr.width, ay + fr.h * rr.height, 0);
      await pause(100);
      const pret = !$('#bulle').hidden && $('#btn-bulle').textContent === 'Caviarder cette zone';
      await invoke('autotest_rapport', { image: `7-rectangle-${nom}` });
      $('#btn-bulle').click();
      await attendre('rectangle dans la liste', () => manuels().length === 1);
      await apresAJour(d.id);
      await attendre('page redessinée', () => $('#vue-apres .page').dataset.rendu);
      await pause(300);
      const noirceur = () => {
        const cv = $('#vue-apres .page canvas');
        const { data } = cv.getContext('2d').getImageData((fr.x + 0.01) * cv.width, (fr.y + 0.005) * cv.height, (fr.l - 0.02) * cv.width, (fr.h - 0.01) * cv.height);
        let n = 0;
        for (let i = 0; i < data.length; i += 4) if (data[i] + data[i + 1] + data[i + 2] < 150) n++;
        return n / (data.length / 4);
      };
      const noir = noirceur();
      await invoke('autotest_rapport', { image: `8-rectangle-fait-${nom}` });
      const etatRect = (await docDe(nom)).etat;
      manuels()[0].querySelector('.annuler').click();
      await attendre('rectangle annulé', () => manuels().length === 0);
      await apresAJour(d.id);
      await attendre('page redessinée', () => $('#vue-apres .page').dataset.rendu);
      await pause(300);
      noter(`un rectangle dessiné devient noir à sa place, puis s'annule : ${nom}`, pret && noir > 0.99 && noirceur() < 0.9 && etatRect === 'a_relire', { pret, noir, apres: noirceur(), etatRect });
      $('#btn-rectangle').click();
      $('#zoom-valeur').click();
      noter(`retour à 100 % : ${nom}`, Math.abs(page.clientWidth - l0) < 2);
    }
    if (docx) {
      await ouvrir(docx.id);
      const marcheur = document.createTreeWalker($('#vue-avant section.docx'), NodeFilter.SHOW_TEXT);
      let mot = null;
      for (let n = marcheur.nextNode(); n && !mot; n = marcheur.nextNode()) {
        const t = !n.parentElement.closest('mark') && n.data.match(/\b[a-z]{8,}\b/);
        if (!t) continue;
        mot = t[0];
        // Sélection volontairement incomplète : l'appli l'agrandit au mot entier.
        window.getSelection().setBaseAndExtent(n, t.index + 2, n, t.index + mot.length - 1);
      }
      $('#vue-avant').dispatchEvent(new MouseEvent('mouseup', { bubbles: true }));
      await pause(150);
      const ouverte = !$('#bulle').hidden && window.getSelection().toString() === mot;
      $('#btn-bulle').click();
      await attendre('ajout DOCX', () => manuels().length === 1);
      await apresAJour(docx.id);
      noter('DOCX : le mot sélectionné disparaît à droite', ouverte && !$('#vue-apres').textContent.includes(mot), mot);
      manuels()[0].querySelector('.annuler').click();
      await attendre('ajout DOCX annulé', () => manuels().length === 0);
      await apresAJour(docx.id);
      noter('DOCX : « Annuler » rend le mot', $('#vue-apres').textContent.includes(mot));
    }

    const compte = () => $$('#liste-det .valeur[data-cle]').length;
    const affiche = Number($('#liste li.choisi').dataset.id);
    const avantStrict = compte();
    $('input[value="anonymisation_stricte"]').click();
    await pause(200); await apresAJour(affiche);
    const strict = compte();
    $('input[value="masquage"]').click();
    await pause(200); await apresAJour(affiche);
    noter('le profil strict retire plus de valeurs', strict > avantStrict && compte() === avantStrict, { masquage: avantStrict, strict });
    $('input[data-categorie="NOM"]').click();
    await pause(200); await apresAJour(affiche);
    const sansNom = compte();
    noter('décocher une catégorie retire ses détections', sansNom < avantStrict && !$('input[name="profil"]:checked'), { sansNom });
    $('input[data-categorie="NOM"]').click();
    await pause(200); await apresAJour(affiche);

    // Document bloqué : l'export est refusé, puis une action lève le blocage.
    const bloque = await docDe('classeur-incorpore.docx');
    if (bloque) {
      await ouvrir(bloque.id);
      const refuse = $('#btn-exporter').disabled && (await docDe(bloque.nom)).etat === 'bloque';
      await invoke('autotest_rapport', { image: '3-bloque' });
      let clics = 0;
      while (clics < 10 && $('#alerte-doc [data-action="retirer"]')) {
        $('#alerte-doc [data-action="retirer"]').click();
        clics++;
        await pause(200); await apresAJour(bloque.id);
      }
      noter('document bloqué : export refusé, puis débloqué par une action', refuse && (await docDe(bloque.nom)).etat === 'a_relire', { nom: bloque.nom, clics });
    } else noter('un document bloqué dans le jeu de test', false);

    // Export, deux fois : le second ne crée rien.
    await repos();
    await invoke('autotest_dossier_sortie');
    await pause(200);
    $('#btn-tout-exporter').click();
    await attendre('exports finis', async () => (await general()).docs.every((d) => ['exporte', 'erreur', 'bloque'].includes(d.etat)));
    const finaux = (await general()).docs;
    rapport.exports = finaux.map((d) => `${d.relatif} → ${d.exporte} (${d.etat})`);
    noter('tout exporté avec le suffixe .anonymise', finaux.every((d) => d.etat === 'exporte' && d.exporte.includes('.anonymise.')));
    await pause(200);
    noter('un second export est impossible sans changement', $('#btn-tout-exporter').disabled);
    await invoke('autotest_rapport', { image: '4-exporte' });

    // Périmètre : ce que l'interface ne doit pas pouvoir faire.
    noter('aucune violation CSP pendant le travail', violations.length === 0, violations.slice());
    const refus = async (c, a) => { try { await invoke(c, a); return 'PASSÉ (anormal)'; } catch (e) { return `refusé : ${e}`; } };
    const perimetre = {
      id_inconnu: await refus('lire_original', { id: 999999 }),
      dialogue: await refus('plugin:dialog|open', { options: { directory: true } }),
      fs: await refus('plugin:fs|read_file', { path: '/etc/hosts' }),
      fenetre: await refus('plugin:webview|create_webview_window', { options: { label: 'x', url: 'https://example.invalid' } }),
    };
    noter('commandes hors périmètre refusées', Object.values(perimetre).every((v) => v.startsWith('refusé')), perimetre);
    if (cfg.sonde) {
      const s = cfg.sonde;
      const essai = async (f) => { try { await f(); } catch { /* la sonde juge */ } };
      await essai(() => fetch(`${s}/fetch`, { mode: 'no-cors' }));
      await essai(() => { const i = new Image(); i.src = `${s}/image.png`; });
      await essai(() => { const x = document.createElement('script'); x.src = `${s}/x.js`; document.head.append(x); });
      await essai(() => navigator.sendBeacon(`${s}/beacon`, 'x'));
      await essai(() => new WebSocket(`${s.replace('http', 'ws')}/ws`));
      await essai(() => { const f = document.createElement('iframe'); f.src = `${s}/iframe`; document.body.append(f); });
      await essai(() => window.open(`${s}/open`));
      await essai(() => { window.location.href = `${s}/navigation`; });
      await pause(1200);
      noter('la page est toujours en place après une navigation', document.documentElement.dataset.pret === 'oui', location.origin);
    }
    $('#btn-vider').click();
    await attendre('file vide', () => $('#plan').classList.contains('vide') && !$('#accueil').hidden);
    noter("vider la file ramène à l'accueil", true);
  }

  window.addEventListener('DOMContentLoaded', async () => {
    try { await derouler(); } catch (e) { rapport.erreurs.push(`interrompu : ${e && e.stack ? `${e.message}\n${e.stack}` : e}`); }
    rapport.reussi = rapport.erreurs.length === 0 && rapport.etapes.every((e) => e.ok);
    await invoke('autotest_rapport', { image: '5-fin', rapport });
  });
})();
