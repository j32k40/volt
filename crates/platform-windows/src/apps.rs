//! Applis du menu Démarrer et du Microsoft Store.
//!
//! Le dossier virtuel « Applications » de Windows réunit les deux : c'est la
//! liste affichée par le menu Démarrer lui-même.

use crate::Result;
use crate::shell::{ItemId, execute, execute_as_admin, take_string};
use volt_core::apps::App;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT,
    SHGetKnownFolderItem, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};

/// COM doit être actif sur ce fil (voir `Com`).
pub fn list() -> Result<Vec<App>> {
    // SAFETY: interfaces COM renvoyées et libérées par la crate `windows`.
    let items: IEnumShellItems = unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        folder.BindToHandler(None, &BHID_EnumItems)?
    };
    let mut apps = Vec::new();
    loop {
        let mut next = [None];
        let mut got = 0;
        // SAFETY: `next` et `got` sont valides pendant l'appel.
        unsafe { items.Next(&mut next, Some(&mut got))? };
        let [Some(item)] = next else { break };
        // Une appli illisible ne doit pas masquer les autres.
        // SAFETY: les chaînes renvoyées sont reprises et libérées par `take_string`.
        let texts = unsafe {
            item.GetDisplayName(SIGDN_NORMALDISPLAY).and_then(|name| {
                let name = take_string(name);
                Ok((
                    name,
                    take_string(item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING)?),
                ))
            })
        };
        if let Ok((name, id)) = texts
            && !name.trim().is_empty()
            && !id.is_empty()
        {
            apps.push(App { name, id });
        }
    }
    Ok(apps)
}

fn item(app: &App) -> Result<ItemId> {
    ItemId::parse(&format!("shell:AppsFolder\\{}", app.id))
}

/// Lance l'appli en demandant l'accord de l'administrateur.
pub fn launch_as_admin(app: &App) -> Result<()> {
    execute_as_admin(&item(app)?)
}

/// Lance l'appli par son identifiant d'objet, sans ligne de commande.
pub fn launch(app: &App) -> Result<()> {
    execute(&item(app)?)
}

pub fn icon(app: &App, size: i32) -> Result<crate::icon::Icon> {
    crate::icon::of(&item(app)?, size)
}
