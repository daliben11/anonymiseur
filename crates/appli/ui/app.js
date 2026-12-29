// Interface de l'anonymiseur. Aucune ressource distante : tout vient du dossier ui/.
//
// Règles :
//   - l'interface ne connaît aucun chemin de fichier : elle parle au cœur Rust par identifiant ;
//   - l'état vit côté Rust. L'interface l'affiche et envoie des demandes ;
//   - la vue « après » affiche les octets du fichier PRODUIT PAR LE MOTEUR, jamais un calque ;
//   - tout texte venu d'un document passe par textContent, jamais par innerHTML.
import { invoke } from './vendor/tauri/core.js';
import { listen } from './vendor/tauri/event.js';
import * as pdfjs from './vendor/pdfjs/pdf.min.mjs';

const base = (rel) => new URL(rel, import.meta.url).href;
pdfjs.GlobalWorkerOptions.workerSrc = base('./vendor/pdfjs/pdf.worker.min.mjs');
const OPTIONS_PDF = {
  cMapUrl: base('./vendor/pdfjs/cmaps/'),
  cMapPacked: true,
  standardFontDataUrl: base('./vendor/pdfjs/standard_fonts/'),
  wasmUrl: base('./vendor/pdfjs/wasm/'),
  iccUrl: base('./vendor/pdfjs/iccs/'),
  enableXfa: false,
};
// renderAltChunks crée un cadre HTML à partir du document : coupé.
const OPTIONS_DOCX = { className: 'docx', inWrapper: true, useBase64URL: false, renderComments: false, renderAltChunks: false };

const LIBELLES_ETAT = {
  en_attente: 'en attente',
  analyse: 'analyse…',
  a_relire: 'à relire',
  exporte: 'exporté',
  bloque: 'bloqué',
  erreur: 'erreur',
};
const LIBELLES_ACTION = { retirer: 'Retirer cette partie', couvrir: "Couvrir d'un pavé" };
const FAITS_ACTION = { retirer: 'retirée', couvrir: 'couverte' };
// Une couleur par famille de catégories.
const FAMILLES = {
  NOM: 'personne', DATE_NAISSANCE: 'personne', AUTEUR: 'personne',
  TEL: 'contact', EMAIL: 'contact', ADRESSE: 'contact',
  NIR: 'officiel', RPPS: 'officiel', PIECE_IDENTITE: 'officiel', MATRICULE: 'officiel', PLAQUE: 'officiel',
  SOCIETE: 'societe', SIREN: 'societe', SIRET: 'societe', TVA: 'societe', IBAN: 'societe', CARTE_BANCAIRE: 'societe',
  REF: 'reference',
  DATE: 'date', MONTANT: 'date',
};
const famille = (categorie) => FAMILLES[categorie] || 'autre';

const $ = (id) => document.getElementById(id);

function el(nom, props = {}, ...enfants) {
  const e = Object.assign(document.createElement(nom), props);
  e.append(...enfants);
  return e;
}

function statut(texte) { $('statut').textContent = texte; }
const messageDe = (e) => String(e && e.message ? e.message : e);

function octetsLisibles(n) {
  return n < 1024 ? `${n} o` : n < 1048576 ? `${Math.round(n / 1024)} Ko` : `${(n / 1048576).toFixed(1).replace('.', ',')} Mo`;
}
const pluriel = (n, un, plusieurs) => `${n} ${n > 1 ? plusieurs : un}`;

const etat = {
  general: null,
  docs: new Map(),   // id -> DocVue
  choisi: null,
  detail: null,      // DocDetail du document choisi
  jeton: 0,          // change à chaque changement de document affiché
  avantDe: null,     // id de l'original affiché à gauche
  apresDe: null,     // « id:révision » du fichier produit affiché à droite
  marques: null,     // signature des détections posées à gauche
  active: null,      // clé de la valeur choisie dans la liste
};

/** Appelle une commande Rust. Une erreur va dans la barre d'état. */
async function demander(commande, args) {
  try {
    return await invoke(commande, args);
  } catch (e) {
    statut(messageDe(e));
    return undefined;
  }
}

// ------------------------------------------------------------------ état général

let generalDemande = 0;
async function rafraichirGeneral() {
  const n = ++generalDemande;
  const g = await invoke('etat_general');
  if (n !== generalDemande) return;
  etat.general = g;
  etat.docs = new Map(g.docs.map((d) => [d.id, d]));
  if (etat.choisi != null && !etat.docs.has(etat.choisi)) await fermerDocument();
  dessinerGeneral();
  dessinerFile();
}

function dessinerGeneral() {
  const g = etat.general;
  $('rappel-texte').textContent = g.rappel;
  $('dossier-sortie').textContent = g.dossier_sortie || 'Non choisi';
  $('dossier-sortie').title = g.dossier_sortie || '';

  const m = g.moteur;
  $('bandeau-modele').hidden = m.etat !== 'modele_absent';
  $('raison-modele').textContent = m.raison || '';
  const etatMoteur = $('etat-moteur');
  etatMoteur.className = 'etat-moteur';
  if (m.etat === 'chargement') {
    etatMoteur.textContent = 'Chargement du modèle…';
  } else if (m.etat === 'pret') {
    etatMoteur.textContent = m.avertissement || (m.modele ? 'Modèle chargé' : 'Sans modèle : règles seules');
    if (m.avertissement || !m.modele) etatMoteur.classList.add('attention');
  } else {
    etatMoteur.textContent = '';
  }

  for (const r of document.querySelectorAll('input[name="profil"]')) r.checked = r.value === g.profil;
  const cochees = g.categories.filter((c) => c.cochee).length;
  $('compte-categories').textContent = `${cochees} sur ${g.categories.length}${g.profil ? '' : ' · choix personnalisé'}`;
  $('liste-categories').replaceChildren(...g.categories.map((c) => {
    const coche = el('input', { type: 'checkbox', checked: c.cochee });
    coche.dataset.categorie = c.categorie;
    coche.addEventListener('change', () => demander('regler_categorie', { categorie: c.categorie, cochee: coche.checked, affiche: etat.choisi }));
    return el('label', {}, coche, el('span', { className: `puce f-${famille(c.categorie)}` }), c.libelle);
  }));

  const terme = (texte, genre) => {
    const retirer = el('button', { type: 'button', textContent: '×', title: 'Retirer ce terme' });
    retirer.setAttribute('aria-label', `Retirer le terme ${texte}`);
    retirer.addEventListener('click', () => demander('retirer_terme', { terme: texte, affiche: etat.choisi }));
    return el('span', { className: `terme ${genre}` }, el('small', { textContent: genre === 'garder' ? 'garder' : 'caviarder' }), el('span', { textContent: texte }), retirer);
  };
  $('termes').replaceChildren(
    ...g.termes_a_caviarder.map((t) => terme(t, 'caviarder')),
    ...g.termes_a_garder.map((t) => terme(t, 'garder')),
  );
}

// ------------------------------------------------------------------ file

function dessinerFile() {
  const docs = [...etat.docs.values()];
  $('plan').classList.toggle('vide', docs.length === 0);
  $('compte').textContent = docs.length;
  $('btn-vider').disabled = docs.length === 0;
  const prets = docs.filter((d) => d.etat === 'a_relire').length;
  $('btn-tout-exporter').disabled = prets === 0;
  $('btn-tout-exporter').textContent = prets ? `Tout exporter (${prets})` : 'Tout exporter';
  $('liste').replaceChildren(...docs.map(ligneDoc));
  dessinerExport();
}

function ligneDoc(d) {
  const details = [];
  if (d.relatif !== d.nom) details.push(d.relatif);
  if (d.etat === 'en_attente' || d.etat === 'analyse') details.push(octetsLisibles(d.taille));
  else if (d.etat === 'exporte') details.push(`→ ${d.exporte}`);
  else if (d.etat === 'bloque') details.push(pluriel(d.raisons, 'point à régler', 'points à régler'));
  else if (d.etat === 'a_relire') details.push(`${d.retenues} sur ${pluriel(d.proposees, 'détection', 'détections')}`);
  if (d.message) details.push(d.message);

  const ouvrir = el('button', { type: 'button', className: 'ligne' },
    el('span', { className: 'type', textContent: d.format.toUpperCase() }),
    el('span', { className: 'milieu' },
      el('span', { className: 'nom', textContent: d.nom, title: d.relatif }),
      el('span', { className: 'infos', textContent: details.join(' · '), title: details.join(' · ') })),
    el('span', { className: `etat ${d.etat}${d.occupe ? ' occupe' : ''}`, textContent: LIBELLES_ETAT[d.etat] }));
  ouvrir.addEventListener('click', () => choisir(d.id));
  const retirer = el('button', { type: 'button', className: 'retirer', textContent: '×', title: "Retirer de la file. L'original reste intact." });
  retirer.setAttribute('aria-label', `Retirer ${d.nom} de la file`);
  retirer.addEventListener('click', () => demander('retirer_document', { id: d.id }));
  const li = el('li', { className: d.id === etat.choisi ? 'choisi' : '' }, ouvrir, retirer);
  li.dataset.id = d.id;
  li.dataset.etat = d.etat;
  return li;
}

let dessinDemande = false;
/** Regroupe les événements. Pas de requestAnimationFrame : il s'arrête quand la fenêtre est cachée. */
function dessinerFileBientot() {
  if (dessinDemande) return;
  dessinDemande = true;
  setTimeout(() => { dessinDemande = false; dessinerFile(); }, 30);
}

function direBilan(b) {
  if (!b || b.origine === 'retrait') return;
  if (b.origine === 'vidage') { statut('File vidée. Les originaux restent intacts.'); return; }
  const morceaux = [pluriel(b.ajoutes, 'document ajouté', 'documents ajoutés')];
  if (b.doublons) morceaux.push(`${b.doublons} déjà dans la file`);
  if (b.ignores) morceaux.push(`${pluriel(b.ignores, 'fichier ignoré', 'fichiers ignorés')} (${b.details[0]})`);
  if (b.tronque) morceaux.push('limite de la file atteinte');
  if (b.erreurs.length) morceaux.push(b.erreurs[0]);
  statut(morceaux.join(' · '));
}

// ------------------------------------------------------------------ document affiché

async function fermerDocument() {
  etat.jeton++;
  Object.assign(etat, { choisi: null, detail: null, avantDe: null, apresDe: null, marques: null, active: null });
  await Promise.all([poserVue($('vue-avant'), null), poserVue($('vue-apres'), null)]);
  $('comparaison').hidden = true;
  $('accueil').hidden = false;
  dessinerDetail();
}

async function choisir(id) {
  if (!etat.docs.has(id) || etat.choisi === id) return;
  etat.jeton++;
  Object.assign(etat, { choisi: id, detail: null, avantDe: null, apresDe: null, marques: null, active: null });
  $('accueil').hidden = true;
  $('comparaison').hidden = false;
  const doc = etat.docs.get(id);
  $('titre-avant').textContent = doc.nom;
  poserVue($('vue-avant'), null, 'Ouverture…');
  poserVue($('vue-apres'), null, 'Analyse en cours…');
  dessinerFile();
  dessinerDetail();
  await actualiser();
}

let actualisation = null;
let encore = false;
/** Relit le document choisi et met les deux vues à jour. Un seul passage à la fois. */
function actualiser() {
  if (actualisation) { encore = true; return actualisation; }
  actualisation = (async () => {
    do {
      encore = false;
      try { await actualiserUneFois(); } catch (e) { statut(messageDe(e)); }
    } while (encore);
  })().finally(() => { actualisation = null; });
  return actualisation;
}

async function actualiserUneFois() {
  const id = etat.choisi;
  const jeton = etat.jeton;
  const perime = () => { if (jeton !== etat.jeton) { encore = true; return true; } return false; };
  if (id == null) return;
  const detail = await invoke('document', { id });
  if (perime()) return;
  etat.detail = detail;
  dessinerDetail();

  // Vue « avant » : une seule fois par document.
  if (etat.avantDe !== id) {
    try {
      const vue = await rendre(detail.doc.format, await invoke('lire_original', { id }));
      if (perime()) { vue.fermer(); return; }
      await poserVue($('vue-avant'), vue);
    } catch (e) {
      if (perime()) return;
      await poserVue($('vue-avant'), null, `Ce document ne s'affiche pas : ${messageDe(e)}`);
    }
    etat.avantDe = id;
    etat.marques = null;
  }
  poserMarques();

  // Vue « après » : à chaque nouveau fichier produit.
  const p = detail.produit;
  if (p) {
    const cle = `${id}:${p.revision}`;
    if (etat.apresDe !== cle) {
      try {
        const vue = await rendre(detail.doc.format, await invoke('lire_apercu', { id }));
        if (perime()) { vue.fermer(); return; }
        const haut = $('vue-apres').scrollTop;
        await poserVue($('vue-apres'), vue);
        $('vue-apres').scrollTop = haut;
        $('vue-apres').dataset.revision = p.revision;
      } catch (e) {
        if (perime()) return;
        await poserVue($('vue-apres'), null, `L'aperçu ne s'affiche pas : ${messageDe(e)}`);
      }
      etat.apresDe = cle;
    }
  } else if (detail.doc.etat === 'erreur') {
    await poserVue($('vue-apres'), null, "Aucun fichier produit.");
    etat.apresDe = null;
  }
}

// ------------------------------------------------------------------ rendu

/** Rend un fichier hors de la page. Résultat : { type, noeud, pages?, visible(), fermer() }. */
async function rendre(format, octets) {
  return format === 'pdf' ? rendrePdf(octets) : rendreDocx(octets);
}

async function rendrePdf(octets) {
  const tache = pdfjs.getDocument({ data: new Uint8Array(octets), ...OPTIONS_PDF });
  const pdf = await tache.promise;
  const noeud = el('div', { className: 'pages' });
  const pages = [];
  for (let n = 1; n <= pdf.numPages; n++) {
    const page = await pdf.getPage(n);
    const viewport = page.getViewport({ scale: 1 });
    const canvas = el('canvas');
    const calque = el('div', { className: 'calque' });
    const div = el('div', { className: 'page' }, canvas, calque);
    div.style.aspectRatio = `${viewport.width} / ${viewport.height}`;
    div.dataset.page = n;
    noeud.append(div);
    pages.push({ page, viewport, canvas, calque, div, etat: 'vide' });
  }
  // Une page est dessinée quand elle approche de l'écran : un long PDF ne fige pas l'appli.
  let observateur = null;
  const dessiner = async (p) => {
    if (p.etat !== 'vide') return;
    p.etat = 'en cours';
    const largeur = Math.max(700, p.div.clientWidth) * (window.devicePixelRatio || 1);
    const viewport = p.page.getViewport({ scale: Math.min(4, largeur / p.viewport.width) });
    p.canvas.width = Math.floor(viewport.width);
    p.canvas.height = Math.floor(viewport.height);
    try {
      await p.page.render({ canvas: p.canvas, viewport }).promise;
      p.etat = 'fait';
      p.div.dataset.rendu = 'oui';
    } catch (e) {
      p.etat = 'erreur';
      p.div.dataset.rendu = 'erreur';
      statut(`Page ${p.div.dataset.page} : affichage impossible (${messageDe(e)}).`);
    }
  };
  return {
    type: 'pdf',
    noeud,
    pages,
    visible(conteneur) {
      observateur = new IntersectionObserver((entrees) => {
        for (const x of entrees) if (x.isIntersecting) dessiner(pages[x.target.dataset.page - 1]);
      }, { root: conteneur, rootMargin: '600px 0px' });
      for (const p of pages) observateur.observe(p.div);
    },
    fermer() {
      if (observateur) observateur.disconnect();
      tache.destroy();
    },
  };
}

async function rendreDocx(octets) {
  const noeud = el('div', { className: 'docx-hote' });
  await window.docx.renderAsync(octets, noeud, null, OPTIONS_DOCX);
  return { type: 'docx', noeud, visible() { ajusterLargeur(); }, fermer() {} };
}

const vues = new Map(); // conteneur -> vue affichée

async function poserVue(conteneur, vue, message) {
  const ancienne = vues.get(conteneur);
  vues.delete(conteneur);
  delete conteneur.dataset.revision;
  if (vue) {
    vues.set(conteneur, vue);
    conteneur.replaceChildren(vue.noeud);
    vue.visible(conteneur);
  } else {
    conteneur.replaceChildren(...(message ? [el('p', { className: 'vue-message', textContent: message })] : []));
  }
  if (ancienne) ancienne.fermer();
}

/** Un DOCX a une largeur fixe : on le réduit à la largeur du volet. */
function ajusterLargeur() {
  for (const [conteneur, vue] of vues) {
    if (vue.type !== 'docx') continue;
    vue.noeud.style.zoom = 1;
    const section = vue.noeud.querySelector('section.docx');
    const dispo = conteneur.clientWidth - 28;
    if (section && section.offsetWidth > dispo && dispo > 100) vue.noeud.style.zoom = dispo / section.offsetWidth;
  }
}

// ------------------------------------------------------------------ marques de la vue « avant »

function poserMarques() {
  const vue = vues.get($('vue-avant'));
  const analyse = etat.detail && etat.detail.analyse;
  if (!vue || !analyse) return;
  const signature = JSON.stringify(analyse.detections.map((d) => [d.cle, d.detection.zone, d.debut_utf16]));
  if (etat.marques !== signature) {
    if (vue.type === 'pdf') marquerPdf(vue, analyse.detections);
    else marquerDocx(vue.noeud, analyse.detections);
    etat.marques = signature;
  }
  const decochees = new Set(etat.detail.decochees);
  for (const m of $('vue-avant').querySelectorAll('[data-cle]')) {
    m.classList.toggle('ecartee', decochees.has(m.dataset.cle));
    m.classList.toggle('actif', m.dataset.cle === etat.active);
  }
}

/** Boîtes d'une détection sur l'écran. Les mots qui se suivent sur une ligne font un seul rectangle. */
function rectangles(vue, boites) {
  const rects = [];
  for (const b of boites) {
    const p = b.repere === 'points_pdf' && vue.pages[(b.page ?? 0) - 1];
    if (!p) continue;
    // Le viewport applique la rotation de la page et retourne l'axe vertical.
    const points = b.quad.points.map((q) => p.viewport.convertToViewportPoint(q.x, q.y));
    const xs = points.map((q) => q[0]);
    const ys = points.map((q) => q[1]);
    const r = { p, x0: Math.min(...xs), y0: Math.min(...ys), x1: Math.max(...xs), y1: Math.max(...ys) };
    const v = rects[rects.length - 1];
    const h = v ? Math.min(r.y1 - r.y0, v.y1 - v.y0) : 0;
    if (v && v.p === p && Math.min(r.y1, v.y1) - Math.max(r.y0, v.y0) > 0.6 * h && r.x0 >= v.x0 && r.x0 - v.x1 < h) {
      Object.assign(v, { y0: Math.min(v.y0, r.y0), x1: Math.max(v.x1, r.x1), y1: Math.max(v.y1, r.y1) });
    } else {
      rects.push(r);
    }
  }
  return rects;
}

function marquerPdf(vue, detections) {
  for (const p of vue.pages) p.calque.replaceChildren();
  for (const d of detections) {
    for (const { p, x0, y0, x1, y1 } of rectangles(vue, d.boites)) {
      const pc = (v, total) => `${(100 * v) / total}%`;
      const div = el('div', { className: `boite f-${famille(d.detection.categorie)}` });
      div.dataset.cle = d.cle;
      Object.assign(div.style, {
        left: pc(x0 - 1, p.viewport.width),
        top: pc(y0 - 1, p.viewport.height),
        width: pc(x1 - x0 + 2, p.viewport.width),
        height: pc(y1 - y0 + 2, p.viewport.height),
      });
      p.calque.append(div);
    }
  }
}

const SPECIAUX = /[.*+?^${}()|[\]\\]/g;

/** Texte affiché d'un DOCX, avec le lien entre positions et nœuds. */
function texteDocx(racine) {
  const marcheur = document.createTreeWalker(racine, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT, {
    acceptNode: (n) => {
      if (n.nodeType === Node.TEXT_NODE || n.localName === 'br') return NodeFilter.FILTER_ACCEPT;
      return n.localName === 'style' || n.localName === 'script' ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_SKIP;
    },
  });
  let texte = '';
  let bloc = null;
  const segments = [];
  for (let n = marcheur.nextNode(); n; n = marcheur.nextNode()) {
    if (n.localName === 'br') { texte += '\n'; continue; }
    const b = n.parentElement.closest('p, td, th, li') || racine;
    if (bloc && b !== bloc) texte += '\n';
    bloc = b;
    segments.push({ noeud: n, debut: texte.length, fin: texte.length + n.data.length });
    texte += n.data;
  }
  return { texte, segments };
}

/** Le moteur travaille par valeur : on surligne chaque place de chaque valeur dans le texte affiché. */
function marquerDocx(racine, detections) {
  for (const m of racine.querySelectorAll('mark.det')) m.replaceWith(...m.childNodes);
  racine.normalize();
  const valeurs = new Map();
  for (const d of detections) valeurs.set(d.detection.valeur, d);
  const { texte, segments } = texteDocx(racine);
  const places = [];
  for (const [valeur, d] of [...valeurs].sort((a, b) => b[0].length - a[0].length)) {
    const mots = valeur.trim().split(/\s+/).filter(Boolean);
    if (!mots.length) continue;
    const motif = new RegExp(`(?<![\\p{L}\\p{N}])${mots.map((m) => m.replace(SPECIAUX, '\\$&')).join('\\s+')}(?![\\p{L}\\p{N}])`, 'gu');
    for (const t of texte.matchAll(motif)) {
      const place = { debut: t.index, fin: t.index + t[0].length, d };
      if (!places.some((x) => x.debut < place.fin && place.debut < x.fin)) places.push(place);
    }
  }
  // De la fin vers le début : les positions restent justes quand un nœud est coupé.
  places.sort((a, b) => b.debut - a.debut);
  for (const { debut, fin, d } of places) {
    for (const s of segments.filter((x) => x.fin > debut && x.debut < fin).reverse()) {
      const de = Math.max(debut, s.debut) - s.debut;
      const a = Math.min(fin, s.fin) - s.debut;
      if (a < s.noeud.data.length) s.noeud.splitText(a);
      const milieu = de > 0 ? s.noeud.splitText(de) : s.noeud;
      const m = el('mark', { className: `det f-${famille(d.detection.categorie)}` });
      m.dataset.cle = d.cle;
      milieu.replaceWith(m);
      m.append(milieu);
      s.fin = s.debut + de;
    }
  }
}

function montrer(cle) {
  etat.active = cle;
  poserMarques();
  for (const li of $('liste-det').querySelectorAll('.valeur')) li.classList.toggle('active', li.dataset.cle === cle);
  const cible = [...$('vue-avant').querySelectorAll('[data-cle]')].find((m) => m.dataset.cle === cle);
  if (cible) cible.scrollIntoView({ block: 'center', behavior: 'instant' });
  else statut("Cette valeur n'est pas visible à l'écran : elle est dans une partie cachée ou une image du document.");
}

// ------------------------------------------------------------------ panneau : alertes, détections, export

function dessinerDetail() {
  dessinerAlerte();
  dessinerDetections();
  dessinerExport();
}

function dessinerAlerte() {
  const boite = $('alerte-doc');
  const detail = etat.detail;
  const enfants = [];
  let genre = 'info';
  if (detail) {
    const { doc, produit } = detail;
    if (doc.etat === 'erreur') genre = 'erreur';
    if (doc.message) enfants.push(el('p', { textContent: doc.message }));
    if (produit && produit.bloque) {
      genre = 'erreur';
      enfants.push(el('strong', { textContent: "Export bloqué. L'aperçu de droite n'est pas un document sûr." }));
      enfants.push(el('ul', { className: 'raisons' }, ...produit.raisons.map(ligneRaison)));
    }
    if (detail.actions.length) {
      enfants.push(el('ul', { className: 'raisons' }, ...detail.actions.map((a) => {
        const annuler = el('button', { type: 'button', textContent: 'Annuler' });
        annuler.addEventListener('click', () => demander('agir_sur_zone', { id: doc.id, zone: a.zone, action: null }));
        return el('li', {}, el('span', { textContent: `Partie ${FAITS_ACTION[a.action]} : ${a.zone}` }), annuler);
      })));
    }
    const notes = [...new Set([...(detail.analyse ? detail.analyse.avertissements : []), ...(produit ? produit.avertissements : [])])]
      .filter((n) => !n.startsWith("L'outil ne trouve pas toutes les données")); // déjà dit par le rappel permanent
    for (const n of notes) enfants.push(el('p', { textContent: n }));
  }
  boite.hidden = enfants.length === 0;
  boite.className = `alerte-doc ${genre}`;
  boite.replaceChildren(...enfants);
}

function ligneRaison(r) {
  const boutons = r.actions.map((action) => {
    const b = el('button', { type: 'button', textContent: LIBELLES_ACTION[action] });
    b.dataset.action = action;
    b.addEventListener('click', () => demander('agir_sur_zone', { id: etat.choisi, zone: r.zone, action }));
    return b;
  });
  return el('li', {}, el('span', { textContent: r.message }), ...boutons);
}

function dessinerDetections() {
  const detail = etat.detail;
  const analyse = detail && detail.analyse;
  const liste = $('liste-det');
  const haut = liste.scrollTop;
  liste.replaceChildren();
  $('btn-tout').disabled = $('btn-rien').disabled = !analyse || analyse.detections.length === 0;
  $('compte-det').textContent = detail ? `${detail.doc.retenues}/${detail.doc.proposees}` : '0';
  const vide = !analyse || analyse.detections.length + analyse.a_verifier.length === 0;
  $('det-vide').hidden = !vide;
  $('det-vide').textContent = analyse ? 'Aucune détection. Relisez le document en entier.' : etat.choisi == null ? 'Choisissez un document.' : 'Analyse en cours…';
  if (!analyse) return;

  const zones = new Map(analyse.zones.map((z) => [z.zone.id, z.libelle]));
  if (analyse.a_verifier.length) {
    const retenus = new Set(detail.verifier_retenus);
    liste.append(el('section', { className: 'groupe a-verifier' },
      el('h3', { textContent: 'À vérifier' }),
      el('p', { className: 'discret', textContent: "Numéros proches d'un numéro de sécurité sociale. Clé fausse. Cochez pour les retirer." }),
      ...analyse.a_verifier.map((d) => {
        const coche = el('input', { type: 'checkbox', checked: retenus.has(d.rang) });
        coche.addEventListener('change', () => demander('retenir_a_verifier', { id: detail.doc.id, rang: d.rang, retenu: coche.checked }));
        return el('div', { className: 'valeur' }, el('label', {}, coche, el('span', { className: 'texte', textContent: d.detection.valeur })));
      })));
  }

  // Une ligne par valeur, groupée par catégorie, dans l'ordre des catégories du moteur.
  const parCategorie = new Map();
  for (const d of analyse.detections) {
    const cat = d.detection.categorie;
    if (!parCategorie.has(cat)) parCategorie.set(cat, { libelle: d.libelle, valeurs: new Map() });
    const { valeurs } = parCategorie.get(cat);
    if (!valeurs.has(d.cle)) valeurs.set(d.cle, []);
    valeurs.get(d.cle).push(d);
  }
  const decochees = new Set(detail.decochees);
  const ordre = etat.general ? etat.general.categories.map((c) => c.categorie) : [];
  for (const [cat, groupe] of [...parCategorie].sort((a, b) => ordre.indexOf(a[0]) - ordre.indexOf(b[0]))) {
    liste.append(el('section', { className: 'groupe' },
      el('h3', {}, el('span', { className: `puce f-${famille(cat)}` }), groupe.libelle, el('span', { className: 'pastille', textContent: groupe.valeurs.size })),
      ...[...groupe.valeurs].map(([cle, ds]) => ligneValeur(detail.doc.id, cle, ds, decochees.has(cle), zones))));
  }
  liste.scrollTop = haut;
}

function ligneValeur(id, cle, detections, decochee, zones) {
  const valeur = detections[0].detection.valeur;
  const coche = el('input', { type: 'checkbox', checked: !decochee });
  coche.setAttribute('aria-label', `Retirer ${valeur}`);
  coche.addEventListener('change', () => demander('choisir_valeur', { id, cle, cochee: coche.checked }));
  const lieux = [...new Set(detections.map((d) => (d.page ? `page ${d.page}` : zones.get(d.detection.zone) || 'autre partie')))];
  const voir = el('button', { type: 'button', className: 'voir', title: 'Montrer dans le document' },
    el('span', { className: 'texte', textContent: valeur }),
    el('span', { className: 'discret', textContent: `${detections.length > 1 ? `${detections.length} fois · ` : ''}${lieux.join(', ')}` }));
  voir.addEventListener('click', () => montrer(cle));
  const garder = el('button', { type: 'button', className: 'lien garder', textContent: 'Garder', title: 'Garder ce terme lisible dans tous les documents' });
  garder.addEventListener('click', () => demander('garder_terme', { terme: valeur, affiche: etat.choisi }));
  const ligne = el('div', { className: `valeur${decochee ? ' ecartee' : ''}${cle === etat.active ? ' active' : ''}` }, coche, voir, garder);
  ligne.dataset.cle = cle;
  return ligne;
}

function dessinerExport() {
  const d = etat.choisi != null ? etat.docs.get(etat.choisi) : null;
  $('btn-exporter').disabled = !d || d.etat !== 'a_relire';
  const point = d ? d.nom.lastIndexOf('.') : -1;
  const texte = !d ? ''
    : d.etat === 'exporte' ? `Exporté : ${d.exporte}`
      : d.etat === 'bloque' ? "Réglez les points signalés au-dessus du document."
        : d.etat === 'a_relire' ? `Sortie : ${d.nom.slice(0, point)}.anonymise${d.nom.slice(point).toLowerCase()}` : '';
  $('nom-sortie').textContent = texte;
  $('titre-apres').textContent = !d ? 'Fichier produit'
    : d.occupe ? 'Mise à jour…' : d.etat === 'bloque' ? 'Aperçu bloqué' : 'Fichier produit';
}

async function exporter(ids) {
  const n = await demander('exporter', { ids });
  if (n === undefined) return;
  statut(n === null ? 'Export annulé.' : n === 0 ? 'Aucun document à exporter.' : `Export de ${pluriel(n, 'document', 'documents')}…`);
}

// ------------------------------------------------------------------ défilement lié

function lierDefilement(a, b) {
  let maitre = null;
  let minuterie = null;
  const suivre = (source, cible) => () => {
    if (!$('synchro').checked || maitre === cible) return;
    maitre = source;
    const hauteur = Math.max(1, source.scrollHeight - source.clientHeight);
    cible.scrollTop = (source.scrollTop / hauteur) * (cible.scrollHeight - cible.clientHeight);
    clearTimeout(minuterie);
    minuterie = setTimeout(() => { maitre = null; }, 90);
  };
  a.addEventListener('scroll', suivre(a, b), { passive: true });
  b.addEventListener('scroll', suivre(b, a), { passive: true });
}

// ------------------------------------------------------------------ démarrage

async function demarrer() {
  lierDefilement($('vue-avant'), $('vue-apres'));
  window.addEventListener('resize', ajusterLargeur);
  // Un lien dans un document ne s'ouvre jamais.
  for (const v of [$('vue-avant'), $('vue-apres')]) {
    v.addEventListener('click', (e) => { if (e.target.closest('a')) e.preventDefault(); });
  }

  for (const b of ['btn-fichiers', 'btn-fichiers-2']) $(b).addEventListener('click', () => demander('importer_fichiers'));
  for (const b of ['btn-dossier', 'btn-dossier-2']) $(b).addEventListener('click', () => demander('importer_dossier'));
  $('btn-vider').addEventListener('click', () => demander('vider_file'));
  $('btn-sans-modele').addEventListener('click', () => demander('continuer_sans_modele'));
  $('btn-sortie').addEventListener('click', () => demander('choisir_dossier_sortie'));
  $('btn-exporter').addEventListener('click', () => exporter([etat.choisi]));
  $('btn-tout-exporter').addEventListener('click', () => exporter([]));
  $('btn-tout').addEventListener('click', () => demander('tout_cocher', { id: etat.choisi, cochee: true }));
  $('btn-rien').addEventListener('click', () => demander('tout_cocher', { id: etat.choisi, cochee: false }));
  for (const r of document.querySelectorAll('input[name="profil"]')) {
    r.addEventListener('change', () => demander('regler_profil', { profil: r.value, affiche: etat.choisi }));
  }
  $('form-terme').addEventListener('submit', async (e) => {
    e.preventDefault();
    const erreur = $('erreur-terme');
    erreur.hidden = true;
    try {
      await invoke('ajouter_terme', { terme: $('champ-terme').value, affiche: etat.choisi });
      $('champ-terme').value = '';
    } catch (x) {
      erreur.textContent = messageDe(x);
      erreur.hidden = false;
    }
  });

  await listen('etat-general', () => rafraichirGeneral());
  await listen('file-modifiee', async (e) => { await rafraichirGeneral(); direBilan(e.payload); });
  await listen('etat-document', (e) => {
    const d = e.payload;
    if (!etat.docs.has(d.id)) return;
    const avant = etat.docs.get(d.id);
    etat.docs.set(d.id, d);
    if (d.etat === 'exporte' && avant.etat !== 'exporte') statut(`Exporté : ${d.exporte}. Relisez-le.`);
    dessinerFileBientot();
    if (d.id === etat.choisi) actualiser();
  });
  // Survol : retour visuel seulement. Le dépôt est traité côté Rust.
  const voile = (visible) => { $('voile-depot').hidden = !visible; };
  await listen('tauri://drag-enter', () => voile(true));
  await listen('tauri://drag-leave', () => voile(false));
  await listen('tauri://drag-drop', () => voile(false));

  await rafraichirGeneral();
  document.documentElement.dataset.pret = 'oui';
}

demarrer().catch((e) => statut(`Erreur au démarrage : ${messageDe(e)}`));
