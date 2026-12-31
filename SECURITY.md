# Sécurité

## Signaler une faille

Ouvrez un [ticket](https://github.com/j32k40/volt/issues) qui demande un contact
privé, **sans décrire la faille**. Les détails sont échangés ensuite.

Seule la dernière version publiée reçoit des corrections.

## Ce que fait Volt

- Aucune connexion réseau. Une recherche web ouvre votre navigateur.
- Jamais de droits d'administrateur, sauf pour installer ou retirer le service NTFS
  optionnel, avec l'accord demandé par Windows.
- Les PDF et fichiers Office sont lus dans un processus isolé, sans réseau ni accès
  à vos fichiers.
- L'index est lisible par vous seul. Sur une clé USB en FAT ou exFAT, qui ne permet pas
  cette protection, aucun index n'est écrit et le contenu n'est pas indexé.

## Ce qu'il faut savoir

- **Le contenu indexé n'est pas chiffré.** Un mot de passe écrit dans un document
  ordinaire d'un dossier choisi sera dans l'index. Les clés privées, `.env`, coffres
  de mots de passe et profils de navigateur sont exclus d'après leur nom, leur
  emplacement ou leur en-tête : ce n'est pas une garantie absolue.
- **Les programmes ne sont pas signés.** Windows peut afficher un avertissement.
  Vérifiez l'empreinte SHA-256 publiée avec chaque version :

  ```powershell
  Get-FileHash .\volt-1.1.0-setup.exe
  ```

Détails : [modèle de menace](docs/THREAT_MODEL.md).
