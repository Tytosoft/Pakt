# shellcheck shell=bash disable=SC2034,SC2119,SC2120
# Shared functions for pakt-installer.sh and server-setup.sh.
# Loaded with `.`; on load it only defines functions, the text tables PI_DE/PI_EN, PI_LANG and the output settings.
# Requires bash >= 4.2, coreutils, grep, sed, openssl and `ss` (iproute2).

# ---------------------------------------------------------------- Texts (DE/EN)
declare -gA PI_DE=(
    [header_title]='Pakt Installer %s'
    [header_tagline]='Wer darf was, und warum? Zugriffsrechte selbst gehostet verwalten.'
    [header_system]='Pakt %s · %s (%s) · %s vCPU, %s GB RAM'
    [title_environment]='Netzwerkumgebung'
    [environment_lan]='Internes Netz (LAN/VPN, kein eingehender Zugriff aus dem Internet)'
    [environment_internet]='Öffentlich erreichbarer Server (VPS/Root-Server)'
    [ask_fqdn]='FQDN der Instanz (DNS-A/AAAA-Eintrag muss auf diesen Host zeigen)'
    [fqdn_note]='Keine IP-Adresse: WebAuthn/Passkeys verlangen einen Hostnamen.'
    [fqdn_invalid]='Ungültiger FQDN: %s. Erwartet wird ein Name wie pakt.example.com (Kleinbuchstaben, mindestens ein Punkt, keine IP-Adresse).'
    [title_tls]='TLS-Zertifikat'
    [tls_internal]='Interne CA von Pakt (Caddy) erzeugen; Root-Zertifikat danach per GPO/MDM verteilen'
    [tls_custom]='Vorhandenes Zertifikat einbinden (PEM: Zertifikatskette + privater Schlüssel, z. B. aus der AD CS)'
    [tls_letsencrypt]="Let's Encrypt (automatisch)"
    [tls_letsencrypt_note]='Port 80 und 443 müssen aus dem Internet erreichbar sein und der DNS-Eintrag muss auf diesen Host zeigen.'
    [ask_certificate]='Zertifikatskette (PEM)'
    [ask_key]='Privater Schlüssel (PEM)'
    [pem_ok]='Schlüssel passt, SAN enthält %s'
    [pem_unreadable]='Datei nicht lesbar oder kein PEM-Zertifikat: %s'
    [pem_fits_not]='Zertifikat und privater Schlüssel gehören nicht zusammen.'
    [pem_name_missing]='Warnung: Das SAN des Zertifikats enthält %s nicht. Browser melden dann eine Zertifikatswarnung.'
    [title_port]='HTTPS-Port'
    [z_port]='Port'
    [port_invalid]='Ungültiger Port: %s. Erlaubt sind Zahlen von 1 bis 65535.'
    [port_busy]='Port %s/tcp belegt durch %s. Vorschlag:'
    [port_busy_unknown]='Port %s/tcp ist belegt. Vorschlag:'
    [port_no_free]='Kein freier Port zwischen 8443 und 20443 gefunden.'
    [title_network]='Ausgehende Verbindungen'
    [ask_proxy]='HTTP(S)-Proxy (leer = direkt)'
    [proxy_invalid]='Ungültige Proxy-Adresse: %s. Erwartet wird http://host:port oder https://host:port, mit Zugangsdaten http://nutzer:passwort@host:port. Sonderzeichen im Passwort (@ " \\ $ Leerzeichen) bitte prozentcodieren, z. B. @ als %%40.'
    [ask_ca]='TLS-Inspection mit eigener CA? CA-Zertifikat (PEM, leer = no)'
    [ca_invalid]='Kein lesbares PEM-Zertifikat: %s'
    [network_check]='Prüfe %s Adressen'
    [network_all_ok]='Alle %s Adressen erreichbar'
    [network_not_all]='%s von %s Adressen nicht erreichbar'
    [targets_release]='Bitte lassen Sie diese Adressen von Ihrer IT freigeben oder geben Sie einen Proxy an.'
    [ask_docker_restart]='Docker muss für den Proxy oder das Firmenzertifikat neu gestartet werden. Dabei werden alle Container angehalten; nur Container mit der Neustart-Richtlinie always oder unless-stopped starten von selbst wieder (außer Docker läuft mit live-restore). Zulassen? (Der Neustart erfolgt erst nach „Installation starten?“)'
    [docker_without_restart]='Diese Container starten danach nicht von selbst wieder: %s'
    [network_skipped]='curl oder die Zertifikatsliste des Systems (ca-certificates) fehlt: Die Vorabprüfung wird übersprungen, die Verbindungen sind ungeprüft.'
    [docker_restart_needed]='Docker muss für den Proxy oder das Firmenzertifikat neu gestartet werden, auf diesem Server laufen aber andere Container. Es wurde nichts geändert. Starten Sie das Skript mit Terminal erneut und bestätigen Sie den Neustart zu einem passenden Zeitpunkt, oder lassen Sie die Adressen direkt freigeben.'
    [z_docker]='Docker'
    [zv_docker_restart]='Neustart (Proxy/Zertifikat)'
    [proxy_registered]='Proxy für apt und Docker eingetragen.'
    [docker_new_started]='Docker mit Proxy neu gestartet.'
    [title_age]='Backup-Verschlüsselung (age)'
    [age_new]='Neues Schlüsselpaar erzeugen; der private Schlüssel wird einmal angezeigt und nicht gespeichert'
    [age_present]='Vorhandenen Public Key (age1…) verwenden'
    [ask_age_key]='Public Key (age1…)'
    [age_invalid]='Ungültiger age Public Key. Erwartet wird age1 gefolgt von 58 Zeichen (a-z, 0-9).'
    [age_note]='Ohne diesen Schlüssel lassen sich Backups nicht wiederherstellen. Bewahren Sie ihn jetzt an einem sicheren Ort auf (z. B. im Passwortmanager); er wird nicht gespeichert und nicht erneut angezeigt.'
    [age_receipt]='Ich habe den Schlüssel gesichert'
    [title_maintenance]='Systemwartung'
    [ask_updates]='Pakete jetzt aktualisieren (apt-get upgrade)?'
    [ask_restart]='unattended-upgrades mit automatischem Reboot (04:30)?'
    [ask_auto_updates]='Automatische Sicherheitsupdates (unattended-upgrades, täglich)?'
    [auto_restart_without_updates]='--auto-restart yes setzt automatische Sicherheitsupdates voraus und passt nicht zu --auto-updates no.'
    [yes_no_j]='[J/n]'
    [yes_no_n]='[j/N]'
    [http_redirect_off]="Port 80/tcp ist belegt durch %s. Die Weiterleitung von HTTP auf HTTPS entfällt; Let's Encrypt funktioniert weiter über Port 443."
    [ask_ssh]='SSH-Public-Key für den Login (leer = überspringen; Passwort-Login wird danach abgeschaltet)'
    [ssh_invalid]='Kein gültiger SSH-Public-Key.'
    [summary]='Zusammenfassung'
    [z_environment]='Umgebung'
    [z_tls]='TLS'
    [z_proxy]='Proxy'
    [z_backup]='Backup'
    [z_firewall]='Firewall'
    [ask_start]='Installation starten?'
    [environment_name_lan]='internes Netz'
    [environment_name_internet]='öffentlich'
    [choice_invalid]='Ungültige Auswahl: %s'
    [yes_no_invalid]='Bitte mit j oder n antworten.'
    [abort]='Abgebrochen.'
    [pem_encrypted]='Der private Schlüssel ist verschlüsselt (Passphrase). Bitte eine unverschlüsselte Kopie angeben, z. B. mit: openssl pkey -in schluessel.key -out pakt.key'
    [z_fqdn]='FQDN'
    [zv_environment_lan]='internes Netz'
    [zv_environment_internet]='öffentlich erreichbarer Server'
    [zv_tls_internal]='interne CA'
    [zv_tls_custom]='eigenes Zertifikat'
    [zv_tls_letsencrypt]="Let's Encrypt"
    [zv_proxy_direct]='direkt (kein Proxy)'
    [zv_backup_new]='neues age-Paar'
    [zv_backup_present]='vorhandener Public Key'
    [zv_backup_keep]='beibehalten'
    [zv_firewall_ufw]='ufw aktiv → Regel %s/tcp ergänzen'
    [zv_firewall_harden]='ufw: SSH (%s), 80, 443 erlauben, Regeln bleiben'
    [zv_firewall_unchanged]='nicht verändert'
    [docker_without_compose]='Docker ist installiert, aber das Compose-Plugin fehlt. Bitte installieren Sie das Paket docker-compose-plugin (Docker aus den Paketquellen von Docker) bzw. docker-compose-v2 (Docker aus den Paketquellen von Ubuntu) und starten Sie die Einrichtung erneut.'
    [error]='Fehler: %s'
    [option_unknown]='Unbekannte Option %s (Hilfe: --help)'
    [option_value]='Ungültiger Wert für %s: %s'
    [root_needed]='Bitte als root ausführen.'
    [domain_missing]='--domain fehlt oder ist kein gültiger Name.'
    [backup_key_missing]='--backup-key fehlt oder ist kein öffentlicher age-Schlüssel (age1…).'
    [backup_key_doppelt]='--backup-key und --backup-key-generate schließen sich aus.'
    [age_without_terminal]='Ohne Terminal kann der Sicherungsschlüssel nicht erzeugt werden (er muss einmal angezeigt und bestätigt werden). Erzeugen Sie ihn an anderer Stelle (age-keygen) und geben Sie mit --backup-key den öffentlichen Schlüssel an.'
    [age_keygen_error]='age-keygen ist fehlgeschlagen oder lieferte eine unerwartete Ausgabe (Backup-Image vorhanden?).'
    [age_already_present]='In deploy/.env steht bereits ein Sicherungsschlüssel (%s…); er wird nicht ersetzt, damit alte Sicherungen lesbar bleiben.'
    [age_box_title]='PRIVATER SCHLÜSSEL FÜR DIE DATENSICHERUNG'
    [age_letzte4]='Zur Bestätigung die letzten vier Zeichen des Schlüssels eingeben'
    [age_wrong]='Das stimmt nicht mit dem Schlüssel überein.'
    [age_keep]='Vorhandenen Public Key aus deploy/.env beibehalten (%s)'
    [ssh_only_internet]='--ssh-key nur mit --location internet (im internen Netz bleibt SSH unverändert).'
    [image_chars]='--image enthält unerlaubte Zeichen.'
    [version_missing]='--version fehlt oder ist keine Versionsnummer (nötig mit --image).'
    [registry_without_image]='--registry-user nur zusammen mit --image.'
    [registry_chars]='--registry-user enthält unerlaubte Zeichen.'
    [registry_token_missing]='--registry-user: Token als erste Zeile über stdin übergeben.'
    [rclone_invalid]='--rclone braucht eine vorhandene Datei und --rclone-target.'
    [compose_missing]='%s/deploy/compose.yaml fehlt (Installationspaket nach %s entpacken).'
    [archive_oder_image]='--archive oder --image, nicht beides.'
    [archive_file_missing]='--archive: Datei %s fehlt.'
    [archive_name]='--archive: Dateiname nicht erkannt (erwartet pakt-<Version>-amd64.tar oder -arm64.tar).'
    [archive_missing]='--archive fehlt (Datei pakt-<Version>-<Architektur>.tar aus dem Download).'
    [os_not_supported]='Nur Debian und Ubuntu werden unterstützt (gefunden: %s).'
    [tls_custom_files]='--tls custom braucht --certificate und --cert-key.'
    [certificate_without_custom]='--certificate und --cert-key nur mit --tls custom.'
    [port_internet]='Ein öffentlich erreichbarer Server verwendet immer Port 443 (--port nur mit --location intranet).'
    [port_busy_fixed]='Port %s/tcp ist belegt durch %s. Bitte beenden Sie diesen Dienst oder wählen Sie im internen Netz mit --port einen anderen Port.'
    [port_taken]='Port %s/tcp ist belegt. Bitte wählen Sie einen anderen Port.'
    [prozess_unknown]='einen anderen Prozess'
    [s_konfiguration]='Konfiguration'
    [s_system]='System aktualisieren'
    [s_updates]='Automatische Sicherheitsupdates'
    [s_ssh_firewall]='SSH und Firewall'
    [s_docker]='Docker einrichten'
    [s_pakt]='Pakt einrichten (%s)'
    [s_start]='Images laden und Pakt starten'
    [s_warten]='Warten, bis Pakt antwortet'
    [s_done]='Installation abgeschlossen'
    [l_system]='System prüfen'
    [l_network]='Netzwerkzugang prüfen'
    [l_load]='Pakt herunterladen'
    [l_signaturen]='Signaturen prüfen'
    [l_unpack]='Installationspaket entpacken'
    [r_apt_update]='Paketlisten aktualisieren'
    [r_apt_upgrade]='Installierte Pakete aktualisieren'
    [r_apt_install]='Pakete installieren: %s'
    [r_docker_key]='Signaturschlüssel von download.docker.com laden'
    [r_docker_install]='Docker Engine installieren'
    [r_docker_restart]='Docker neu starten'
    [r_images_load]='Images aus dem Archiv laden'
    [r_images_pull]='Images herunterladen'
    [r_images_build]='Images aus dem Quelltext bauen (beim ersten Mal 10 bis 20 Minuten)'
    [r_cosign]='Signatur prüfen: %s'
    [r_compose_up]='Container starten'
    [r_warten]='Pakt startet'
    [r_root_cert]='Root-Zertifikat der internen CA abholen'
    [r_unzip]='unzip installieren'
    [run_error]='Letzte Zeilen aus %s:'
    [upgrade_off]='Pakete werden nicht aktualisiert (--updates no).'
    [uu_with_restart]='Sicherheitsupdates täglich, Neustart bei Bedarf um 04:30.'
    [uu_without_restart]='Sicherheitsupdates täglich, ohne automatischen Neustart.'
    [uu_off]='Automatische Updates nicht eingerichtet.'
    [swap_created]='2 GB Auslagerung angelegt.'
    [ssh_only_key]='SSH: nur noch mit Schlüssel.'
    [ssh_conf_invalid]='SSH-Einstellung ungültig, nicht übernommen.'
    [ssh_without_key]='Ohne --ssh-key bleibt die SSH-Anmeldung, wie sie ist (Passwort möglich).'
    [ssh_unchanged]='SSH: nicht verändert (internes Netz).'
    [firewall_hardened]='Firewall aktiv: eingehend SSH (%s, begrenzt), 80 und 443; vorhandene Regeln bleiben.'
    [firewall_added]='Firewall: Regel für %s/tcp ergänzt.'
    [firewall_unchanged]='Firewall nicht verändert. Geben Sie Port %s/tcp bei Bedarf selbst frei.'
    [docker_present]='Docker vorhanden, wird verwendet.'
    [docker_running_not]='Docker läuft nicht.'
    [docker_logs]='/etc/docker/daemon.json bleibt unverändert, weil schon Container laufen. Begrenzen Sie die Größe der Container-Protokolle bei Bedarf selbst (log-opts max-size).'
    [registry_error]='Anmeldung an %s fehlgeschlagen (Benutzer oder Token falsch?).'
    [registry_logged_in]='An %s angemeldet.'
    [env_created]='deploy/.env mit Zufallspasswörtern angelegt.'
    [env_present]='deploy/.env vorhanden, Passwörter bleiben.'
    [tls_copied]='Zertifikat und Schlüssel nach deploy/tls/ kopiert.'
    [signature_missing]='Signatur %s fehlt (liegt im Download neben dem Archiv).'
    [signature_unreadable]='Signatur %s ist unlesbar.'
    [signature_invalid]='Signatur von %s ungültig. Pakt wird nicht gestartet.'
    [signature_ref_invalid]='Signatur von %s ungültig oder fehlt. Pakt wird nicht gestartet.'
    [signature_valid]='Signatur gültig: %s'
    [cosign_missing]='deploy/cosign.pub fehlt, Signatur wird nicht geprüft.'
    [pakt_responds_not]='Pakt antwortet nicht (Protokoll oben).'
    [pakt_responds]='Pakt antwortet: %s'
    [f_title]='Pakt ist bereit'
    [fl_address]='Adresse'
    [fl_code]='Einrichtungscode'
    [fl_credentials]='Zugangsdaten'
    [fl_monitoring]='Monitoring'
    [fl_updates]='Updates'
    [fl_logs]='Protokolle'
    [fl_installer]='Installer-Log'
    [fl_root_cert]='Root-Zertifikat'
    [f_code]='%s   (beim ersten Aufruf im Einrichtungsassistenten eingeben)'
    [f_credentials]='%s (nur root)'
    [f_monitoring_auth]='Authorization: Bearer <PAKT_HEALTH_TOKEN>'
    [f_updates]='deploy/update.sh file <Archiv> | deploy/update.sh security'
    [f_logs]='cd %s && docker compose logs -f'
    [f_rest]='Nächste Schritte'
    [f_rest_ca]='Root-Zertifikat der internen CA als vertrauenswürdige Stammzertifizierungsstelle auf die Arbeitsplätze verteilen (z. B. per GPO oder MDM). Auf den eigenen Rechner holen, z. B. mit: scp root@%s:%s .'
    [f_rest_ca_passkeys]='Installieren Sie es, bevor Sie den Einrichtungsassistenten öffnen: Passkeys funktionieren erst mit installiertem Root-Zertifikat, bis dahin dient eine Authenticator-App als zweiter Faktor.'
    [f_rest_open]='%s im Browser öffnen und den Einrichtungscode eingeben.'
    [f_rest_doku]='Betrieb, Updates und Datensicherung: docs/de/operations.md'
    [root_cert_missing]='Root-Zertifikat der internen CA nach 60 s nicht gefunden. Später holen mit: docker compose cp caddy:/data/caddy/pki/authorities/local/root.crt %s'
    [z_maintenance]='Wartung'
    [zv_upgrade_yes]='apt-get upgrade'
    [zv_upgrade_no]='kein upgrade'
    [zv_uu_restart]='unattended-upgrades mit Reboot 04:30'
    [zv_uu_without]='unattended-upgrades ohne Reboot'
    [zv_uu_off]='keine unattended-upgrades'
    [z_ssh]='SSH'
    [zv_ssh_key]='nur Schlüssel, Passwort-Login aus'
    [zv_ssh_unchanged]='unverändert'
    [docker_packages_held]='Docker-Pakete (%s) werden beim Aktualisieren übersprungen, weil andere Container laufen.'
    [already_installiert]='Pakt ist hier bereits installiert und läuft (%s). Für Aktualisierungen verwenden Sie %s/deploy/update.sh.'
    [loader_system]='%s, %s'
    [loader_arch]='Architektur %s wird nicht unterstützt (erforderlich: amd64 oder arm64).'
    [loader_tool_missing]='%s fehlt. Bitte installieren Sie es (apt-get install %s) und starten Sie erneut.'
    [loader_unzip_missing]='unzip konnte nicht installiert werden (apt-get). Bitte installieren Sie es von Hand.'
    [loader_feed]='Die neueste Version konnte nicht aus %s ermittelt werden.'
    [loader_download]='Download fehlgeschlagen: %s (bereits geladene Dateien bleiben in %s für einen neuen Versuch).'
    [loader_load]='Lade Pakt %s (%s) nach %s'
    [loader_loaded]='geladen: %s'
    [loader_already_present]='bereits vorhanden: %s'
    [loader_unpacked]='Installationspaket nach %s entpackt.'
    [loader_option_missing]='Option %s braucht einen Wert.'
    [loader_dl_unsicher]='Der Ordner %s gehört nicht root oder ist für andere beschreibbar. Bitte entfernen Sie ihn oder korrigieren Sie Besitzer und Rechte (chown root, chmod 700).'
)

declare -gA PI_EN=(
    [header_title]='Pakt Installer %s'
    [header_tagline]='Who may do what, and why? Self-hosted access rights management.'
    [header_system]='Pakt %s · %s (%s) · %s vCPU, %s GB RAM'
    [title_environment]='Network environment'
    [environment_lan]='Internal network (LAN/VPN, no inbound access from the internet)'
    [environment_internet]='Publicly reachable server (VPS/dedicated server)'
    [ask_fqdn]='FQDN of this instance (the DNS A/AAAA record must point to this host)'
    [fqdn_note]='No IP address: WebAuthn/passkeys require a host name.'
    [fqdn_invalid]='Invalid FQDN: %s. Expected a name like pakt.example.com (lowercase, at least one dot, no IP address).'
    [title_tls]='TLS certificate'
    [tls_internal]='Create an internal CA for Pakt (Caddy); then distribute its root certificate via GPO/MDM'
    [tls_custom]='Use an existing certificate (PEM chain + private key, e.g. from AD CS)'
    [tls_letsencrypt]="Let's Encrypt (automatic)"
    [tls_letsencrypt_note]='Ports 80 and 443 must be reachable from the internet, and the DNS record must point to this host.'
    [ask_certificate]='Certificate chain (PEM)'
    [ask_key]='Private key (PEM)'
    [pem_ok]='Key matches, SAN contains %s'
    [pem_unreadable]='File not readable or not a PEM certificate: %s'
    [pem_fits_not]='The certificate and the private key do not belong together.'
    [pem_name_missing]='Warning: the certificate SAN does not contain %s. Browsers will show a certificate warning.'
    [title_port]='HTTPS port'
    [z_port]='Port'
    [port_invalid]='Invalid port: %s. Use a number from 1 to 65535.'
    [port_busy]='Port %s/tcp is in use by %s. Suggestion:'
    [port_busy_unknown]='Port %s/tcp is in use. Suggestion:'
    [port_no_free]='No free port found between 8443 and 20443.'
    [title_network]='Outbound connections'
    [ask_proxy]='HTTP(S) proxy (empty = direct)'
    [proxy_invalid]='Invalid proxy address: %s. Expected http://host:port or https://host:port, with credentials http://user:password@host:port. Percent-encode special characters in the password (@ " \\ $ space), e.g. @ as %%40.'
    [ask_ca]='TLS inspection with your own CA? CA certificate (PEM, empty = no)'
    [ca_invalid]='Not a readable PEM certificate: %s'
    [network_check]='Checking %s addresses'
    [network_all_ok]='All %s addresses reachable'
    [network_not_all]='%s of %s addresses not reachable'
    [targets_release]='Please ask your IT team to allow these addresses, or specify a proxy.'
    [ask_docker_restart]='Docker has to be restarted for the proxy or the company certificate. This stops all containers; only containers with the restart policy always or unless-stopped come back on their own (unless Docker runs with live-restore). Allow? (The restart only happens after "Start installation?")'
    [docker_without_restart]='These containers will not start again on their own: %s'
    [network_skipped]='curl or the system certificate store (ca-certificates) is missing: the connectivity check is skipped, connections are unverified.'
    [docker_restart_needed]='Docker has to be restarted for the proxy or the company certificate, but other containers are running on this server. Nothing has been changed. Run the script again from a terminal and confirm the restart at a convenient time, or have the addresses allowed for direct access.'
    [z_docker]='Docker'
    [zv_docker_restart]='restart (proxy/certificate)'
    [proxy_registered]='Proxy configured for apt and Docker.'
    [docker_new_started]='Docker restarted with the proxy.'
    [title_age]='Backup encryption (age)'
    [age_new]='Create a new key pair; the private key is shown once and never stored'
    [age_present]='Use an existing public key (age1…)'
    [ask_age_key]='Public key (age1…)'
    [age_invalid]='Invalid age public key. Expected age1 followed by 58 characters (a-z, 0-9).'
    [age_note]='Without this key, backups cannot be restored. Store it in a safe place now (e.g. a password manager); it is not saved anywhere and will not be shown again.'
    [age_receipt]='I have saved the key'
    [title_maintenance]='System maintenance'
    [ask_updates]='Upgrade packages now (apt-get upgrade)?'
    [ask_restart]='unattended-upgrades with automatic reboot (04:30)?'
    [ask_auto_updates]='Automatic security updates (unattended-upgrades, daily)?'
    [auto_restart_without_updates]='--auto-restart yes requires automatic security updates and cannot be combined with --auto-updates no.'
    [yes_no_j]='[Y/n]'
    [yes_no_n]='[y/N]'
    [http_redirect_off]="Port 80/tcp is in use by %s. HTTP will not be redirected to HTTPS; Let's Encrypt still works via port 443."
    [ask_ssh]='SSH public key for login (empty = skip; password login is disabled afterwards)'
    [ssh_invalid]='Not a valid SSH public key.'
    [summary]='Summary'
    [z_environment]='Environment'
    [z_tls]='TLS'
    [z_proxy]='Proxy'
    [z_backup]='Backup'
    [z_firewall]='Firewall'
    [ask_start]='Start installation?'
    [environment_name_lan]='internal network'
    [environment_name_internet]='public'
    [choice_invalid]='Invalid choice: %s'
    [yes_no_invalid]='Please answer y or n.'
    [abort]='Cancelled.'
    [pem_encrypted]='The private key is encrypted (passphrase). Please provide an unencrypted copy, e.g. with: openssl pkey -in key.pem -out pakt.key'
    [z_fqdn]='FQDN'
    [zv_environment_lan]='internal network'
    [zv_environment_internet]='publicly reachable server'
    [zv_tls_internal]='internal CA'
    [zv_tls_custom]='own certificate'
    [zv_tls_letsencrypt]="Let's Encrypt"
    [zv_proxy_direct]='direct (no proxy)'
    [zv_backup_new]='new age key pair'
    [zv_backup_present]='existing public key'
    [zv_backup_keep]='keep current key'
    [zv_firewall_ufw]='ufw active → add rule %s/tcp'
    [zv_firewall_harden]='ufw: allow SSH (%s), 80, 443; rules kept'
    [zv_firewall_unchanged]='unchanged'
    [docker_without_compose]='Docker is installed, but the Compose plugin is missing. Please install the package docker-compose-plugin (Docker from the Docker repositories) or docker-compose-v2 (Docker from the Ubuntu repositories) and run the setup again.'
    [error]='Error: %s'
    [option_unknown]='Unknown option %s (help: --help)'
    [option_value]='Invalid value for %s: %s'
    [root_needed]='Please run as root.'
    [domain_missing]='--domain is missing or not a valid name.'
    [backup_key_missing]='--backup-key is missing or not an age public key (age1…).'
    [backup_key_doppelt]='--backup-key and --backup-key-generate cannot be used together.'
    [age_without_terminal]='The backup key cannot be created without a terminal (it has to be shown once and confirmed). Create it elsewhere (age-keygen) and pass the public key with --backup-key.'
    [age_keygen_error]='age-keygen failed or returned unexpected output (is the backup image available?).'
    [age_already_present]='deploy/.env already contains a backup key (%s…); it will not be replaced, so older backups stay readable.'
    [age_box_title]='PRIVATE KEY FOR YOUR BACKUPS'
    [age_letzte4]='To confirm, enter the last four characters of the key'
    [age_wrong]='That does not match the key.'
    [age_keep]='Keep the existing public key from deploy/.env (%s)'
    [ssh_only_internet]='--ssh-key only works with --location internet (on an internal network SSH is left unchanged).'
    [image_chars]='--image contains invalid characters.'
    [version_missing]='--version is missing or not a version number (required with --image).'
    [registry_without_image]='--registry-user only works together with --image.'
    [registry_chars]='--registry-user contains invalid characters.'
    [registry_token_missing]='--registry-user: pass the token as the first line on stdin.'
    [rclone_invalid]='--rclone requires an existing file and --rclone-target.'
    [compose_missing]='%s/deploy/compose.yaml is missing (extract the installation package to %s).'
    [archive_oder_image]='Use either --archive or --image, not both.'
    [archive_file_missing]='--archive: file %s is missing.'
    [archive_name]='--archive: file name not recognised (expected pakt-<version>-amd64.tar or -arm64.tar).'
    [archive_missing]='--archive is missing (file pakt-<version>-<architecture>.tar from the download).'
    [os_not_supported]='Only Debian and Ubuntu are supported (found: %s).'
    [tls_custom_files]='--tls custom requires --certificate and --cert-key.'
    [certificate_without_custom]='--certificate and --cert-key only work with --tls custom.'
    [port_internet]='A publicly reachable server always uses port 443 (--port only works with --location intranet).'
    [port_busy_fixed]='Port %s/tcp is in use by %s. Please stop that service or, on an internal network, choose another port with --port.'
    [port_taken]='Port %s/tcp is in use. Please choose another port.'
    [prozess_unknown]='another process'
    [s_konfiguration]='Configuration'
    [s_system]='Updating the system'
    [s_updates]='Automatic security updates'
    [s_ssh_firewall]='SSH and firewall'
    [s_docker]='Setting up Docker'
    [s_pakt]='Configuring Pakt (%s)'
    [s_start]='Loading images and starting Pakt'
    [s_warten]='Waiting for Pakt to respond'
    [s_done]='Installation complete'
    [l_system]='Checking the system'
    [l_network]='Checking network access'
    [l_load]='Downloading Pakt'
    [l_signaturen]='Verifying signatures'
    [l_unpack]='Unpacking the installation package'
    [r_apt_update]='Refreshing package lists'
    [r_apt_upgrade]='Upgrading installed packages'
    [r_apt_install]='Installing packages: %s'
    [r_docker_key]='Fetching the signing key from download.docker.com'
    [r_docker_install]='Installing Docker Engine'
    [r_docker_restart]='Restarting Docker'
    [r_images_load]='Loading images from the archive'
    [r_images_pull]='Pulling images'
    [r_images_build]='Building images from source (10 to 20 minutes the first time)'
    [r_cosign]='Verifying signature: %s'
    [r_compose_up]='Starting containers'
    [r_warten]='Pakt is starting'
    [r_root_cert]='Fetching the root certificate of the internal CA'
    [r_unzip]='Installing unzip'
    [run_error]='Last lines of %s:'
    [upgrade_off]='Packages are not upgraded (--updates no).'
    [uu_with_restart]='Daily security updates, reboot at 04:30 when required.'
    [uu_without_restart]='Daily security updates, no automatic reboot.'
    [uu_off]='Automatic updates not configured.'
    [swap_created]='2 GB swap file created.'
    [ssh_only_key]='SSH: key-based login only.'
    [ssh_conf_invalid]='SSH configuration invalid, not applied.'
    [ssh_without_key]='Without --ssh-key the SSH login stays as it is (password login possible).'
    [ssh_unchanged]='SSH: unchanged (internal network).'
    [firewall_hardened]='Firewall active: inbound SSH (%s, rate-limited), 80 and 443; existing rules kept.'
    [firewall_added]='Firewall: rule for %s/tcp added.'
    [firewall_unchanged]='Firewall unchanged. Open port %s/tcp yourself if required.'
    [docker_present]='Docker found, using it.'
    [docker_running_not]='Docker is not running.'
    [docker_logs]='/etc/docker/daemon.json stays unchanged because containers are already running. Limit the size of container logs yourself if required (log-opts max-size).'
    [registry_error]='Login to %s failed (wrong user or token?).'
    [registry_logged_in]='Logged in to %s.'
    [env_created]='deploy/.env created with random passwords.'
    [env_present]='deploy/.env found, passwords are kept.'
    [tls_copied]='Certificate and key copied to deploy/tls/.'
    [signature_missing]='Signature %s is missing (it comes with the download, next to the archive).'
    [signature_unreadable]='Signature %s is unreadable.'
    [signature_invalid]='Signature of %s is invalid. Pakt will not be started.'
    [signature_ref_invalid]='Signature of %s is invalid or missing. Pakt will not be started.'
    [signature_valid]='Signature valid: %s'
    [cosign_missing]='deploy/cosign.pub is missing, the signature is not verified.'
    [pakt_responds_not]='Pakt does not respond (see the log above).'
    [pakt_responds]='Pakt responds: %s'
    [f_title]='Pakt is ready'
    [fl_address]='Address'
    [fl_code]='Setup code'
    [fl_credentials]='Credentials'
    [fl_monitoring]='Monitoring'
    [fl_updates]='Updates'
    [fl_logs]='Logs'
    [fl_installer]='Installer log'
    [fl_root_cert]='Root certificate'
    [f_code]='%s   (enter it in the setup assistant on first access)'
    [f_credentials]='%s (root only)'
    [f_monitoring_auth]='Authorization: Bearer <PAKT_HEALTH_TOKEN>'
    [f_updates]='deploy/update.sh file <archive> | deploy/update.sh security'
    [f_logs]='cd %s && docker compose logs -f'
    [f_rest]='Next steps'
    [f_rest_ca]='Distribute the root certificate of the internal CA to the workstations as a trusted root certification authority (e.g. via GPO or MDM). To copy it to your own computer: scp root@%s:%s .'
    [f_rest_ca_passkeys]='Install it before you open the setup assistant: passkeys only work once the root certificate is installed; until then, use an authenticator app as the second factor.'
    [f_rest_open]='Open %s in your browser and enter the setup code.'
    [f_rest_doku]='Operations, updates and backups: docs/operations.md'
    [root_cert_missing]='Root certificate of the internal CA not found after 60 s. Fetch it later with: docker compose cp caddy:/data/caddy/pki/authorities/local/root.crt %s'
    [z_maintenance]='Maintenance'
    [zv_upgrade_yes]='apt-get upgrade'
    [zv_upgrade_no]='no upgrade'
    [zv_uu_restart]='unattended-upgrades with reboot at 04:30'
    [zv_uu_without]='unattended-upgrades without reboot'
    [zv_uu_off]='no unattended-upgrades'
    [z_ssh]='SSH'
    [zv_ssh_key]='key only, password login disabled'
    [zv_ssh_unchanged]='unchanged'
    [docker_packages_held]='Docker packages (%s) are held back during the upgrade because other containers are running.'
    [already_installiert]='Pakt is already installed and running here (%s). To update, use %s/deploy/update.sh.'
    [loader_system]='%s, %s'
    [loader_arch]='Architecture %s is not supported (required: amd64 or arm64).'
    [loader_tool_missing]='%s is missing. Please install it (apt-get install %s) and run the installer again.'
    [loader_unzip_missing]='unzip could not be installed (apt-get). Please install it manually.'
    [loader_feed]='Could not determine the latest version from %s.'
    [loader_download]='Download failed: %s (files already downloaded stay in %s for the next attempt).'
    [loader_load]='Downloading Pakt %s (%s) to %s'
    [loader_loaded]='downloaded: %s'
    [loader_already_present]='already downloaded: %s'
    [loader_unpacked]='Installation package unpacked to %s.'
    [loader_option_missing]='Option %s needs a value.'
    [loader_dl_unsicher]='The folder %s is not owned by root or is writable by others. Please remove it or fix owner and permissions (chown root, chmod 700).'
)

PI_LANG=en

# pi_language [de|en]: the argument, otherwise PAKT_LANG (de|en), otherwise English. The locale (LANG) is not used:
# English is the default, German only on request (--lang de or PAKT_LANG=de).
pi_language() {
    case "${1:-}" in
        de | en) PI_LANG="$1"; return 0 ;;
    esac
    case "${PAKT_LANG:-}" in
        de | en) PI_LANG="$PAKT_LANG" ;;
        *) PI_LANG=en ;;
    esac
}
pi_language

# t KEY [ARGS...]: text in PI_LANG (printf placeholders %s), without a trailing newline
t() {
    local -n _table="PI_${PI_LANG^^}"
    local _key="$1"
    shift
    if [ -n "${_table[$_key]+x}" ]; then
        # shellcheck disable=SC2059
        printf -- "${_table[$_key]}" "$@"
    else
        printf '%s' "$_key"
    fi
}

# Message with a trailing newline on stderr
pi_message() { t "$@" >&2; echo >&2; }

# ---------------------------------------------------------------- Terminal output (colours, symbols, progress)
# Two modes, decided by pi_ui_init:
#   fancy: stdout and stderr are a terminal (or PAKT_TTY forces one, for tests), NO_COLOR is unset, TERM is set and
#          not "dumb", and the run is not unattended (--yes): colours, progress bar per step, spinner and
#          command output in the installer log instead of on the screen.
#   plain: everything else (logs, CI, pipes, unattended runs): one line per step, no escape sequences, no \r, and
#          command output stays inline as before.
# Symbols: Unicode when the locale is UTF-8, otherwise ASCII (independent of the mode).
# The step counter spans both processes: the loader exports PAKT_PROGRESS_OFFSET (its own number of steps), and
# server-setup.sh continues from there; PI_LOADER_STEPS + PI_SETUP_STEPS is the total of a loader run.
PI_LOADER_STEPS=5
PI_SETUP_STEPS=8
PI_FANCY="" PI_UTF8="" PI_SPIN_PID="" PI_CURSOR_HIDDEN="" PI_LOG="" PI_LOG_OK=""
PI_STEP=0 PI_STEP_OFFSET=0 PI_STEP_TOTAL=0

# pi_ui_init [plain]: choose the output mode; "plain" forces plain output (unattended run)
pi_ui_init() {
    PI_UTF8="" PI_FANCY=""
    case "${LC_ALL:-${LC_CTYPE:-${LANG:-}}}" in *[Uu][Tt][Ff]-8* | *[Uu][Tt][Ff]8*) PI_UTF8=1 ;; esac
    if [ -z "${1:-}" ] && [ -z "${NO_COLOR:-}" ] && [ -n "${TERM:-}" ] && [ "$TERM" != dumb ]; then
        if [ -n "${PAKT_TTY:-}" ] || { [ -t 1 ] && [ -t 2 ]; }; then PI_FANCY=1; fi
    fi
    if [ -n "$PI_UTF8" ]; then
        PI_SYM_OK='✓' PI_SYM_WARN='!' PI_SYM_ERR='✗' PI_SYM_TITLE='▸' PI_SYM_DOT='·'
        PI_BAR_FULL='█' PI_BAR_EMPTY='░' PI_BOX_TOP='╭─' PI_BOX_SIDE='│' PI_BOX_BOTTOM='╰─' PI_LINE='─'
        PI_SPIN_FRAMES=(⠋ ⠙ ⠹ ⠸ ⠼ ⠴ ⠦ ⠧ ⠇ ⠏)
    else
        PI_SYM_OK='+' PI_SYM_WARN='!' PI_SYM_ERR='x' PI_SYM_TITLE='>' PI_SYM_DOT='-'
        PI_BAR_FULL='#' PI_BAR_EMPTY='.' PI_BOX_TOP='+-' PI_BOX_SIDE='|' PI_BOX_BOTTOM='+-' PI_LINE='-'
        PI_SPIN_FRAMES=('|' '/' '-' '\')
    fi
    if [ -n "$PI_FANCY" ]; then
        PI_C_RESET=$'\e[0m' PI_C_BOLD=$'\e[1m' PI_C_DIM=$'\e[2m' PI_C_CYAN=$'\e[36m'
        PI_C_GREEN=$'\e[32m' PI_C_YELLOW=$'\e[33m' PI_C_RED=$'\e[31m'
    else
        PI_C_RESET='' PI_C_BOLD='' PI_C_DIM='' PI_C_CYAN='' PI_C_GREEN='' PI_C_YELLOW='' PI_C_RED=''
    fi
}
pi_ui_init

# pi_width: layout width: terminal width (tput cols, else COLUMNS, else 80), at most 80, at least 40
pi_width() {
    local c=""
    if [ -t 2 ]; then
        c="$( { stty size </dev/tty | cut -d' ' -f2; } 2>/dev/null || true)"
        [[ "$c" =~ ^[0-9]+$ ]] && [ "$c" -gt 0 ] || c="$(tput cols 2>/dev/null || true)"
    fi
    [[ "$c" =~ ^[0-9]+$ ]] && [ "$c" -gt 0 ] || c="${COLUMNS:-}"
    [[ "$c" =~ ^[0-9]+$ ]] || c=80
    [ "$c" -le 80 ] || c=80
    [ "$c" -ge 40 ] || c=40
    printf '%s' "$c"
}

# pi_repeat TEXT N: TEXT N times
pi_repeat() { local s="" i; for ((i = 0; i < $2; i++)); do s+="$1"; done; printf '%s' "$s"; }

# pi_header TITLE [SUBTITLE…]: compact header with a rule underneath (stderr)
pi_header() {
    local w
    w="$(pi_width)"
    printf '\n  %s%s%s%s\n' "$PI_C_BOLD" "$PI_C_CYAN" "$1" "$PI_C_RESET" >&2
    shift
    local line
    for line in "$@"; do printf '  %s%s%s\n' "$PI_C_DIM" "$line" "$PI_C_RESET" >&2; done
    printf '  %s%s%s\n' "$PI_C_DIM" "$(pi_repeat "$PI_LINE" $((w - 4)))" "$PI_C_RESET" >&2
}

# pi_steps OFFSET TOTAL: start the step counter (OFFSET steps already done by an earlier process)
pi_steps() { PI_STEP=0 PI_STEP_OFFSET="$1" PI_STEP_TOTAL="$2"; }

# pi_bar PERCENT WIDTH: progress bar without colour codes
pi_bar() {
    local full=$(($1 * $2 / 100))
    printf '%s%s' "$(pi_repeat "$PI_BAR_FULL" "$full")" "$(pi_repeat "$PI_BAR_EMPTY" $(($2 - full)))"
}

# pi_step KEY [ARGS…]: next step. Plain: "[3/13] Title"; fancy: the same line in colour with the overall progress
# bar right-aligned (percentage of steps already done).
pi_step() {
    pi_spin_stop
    PI_STEP=$((PI_STEP + 1))
    local n=$((PI_STEP_OFFSET + PI_STEP)) total="$PI_STEP_TOTAL" title number
    [ "$total" -ge "$n" ] || total="$n"
    title="$(t "$@")"
    number="[$n/$total]"
    if [ -z "$PI_FANCY" ]; then
        printf '\n%s %s\n' "$number" "$title" >&2
        return 0
    fi
    pi_progress_line "$number" "$title" $(((n - 1) * 100 / total))
}

# pi_progress_line NUMBER TITLE PERCENT: "[n/N] Title ........ ████░░░░  40%" within the layout width
pi_progress_line() {
    local w bar=20 percent gap title="$2"
    w="$(pi_width)"
    percent="$(printf '%3d%%' "$3")"
    gap=$((w - 2 - ${#1} - 1 - ${#title} - 2 - bar - 1 - ${#percent}))
    if [ "$gap" -lt 1 ]; then
        # Too narrow: title on its own line, the bar below it
        printf '\n%s%s%s %s%s%s\n  %s%s%s %s\n' "$PI_C_CYAN" "$1" "$PI_C_RESET" "$PI_C_BOLD" "$title" "$PI_C_RESET" \
            "$PI_C_CYAN" "$(pi_bar "$3" "$bar")" "$PI_C_RESET" "$percent" >&2
        return 0
    fi
    printf '\n%s%s%s %s%s%s %*s %s%s%s %s\n' "$PI_C_CYAN" "$1" "$PI_C_RESET" "$PI_C_BOLD" "$title" "$PI_C_RESET" \
        $((gap + 1)) '' "$PI_C_CYAN" "$(pi_bar "$3" "$bar")" "$PI_C_RESET" "$percent" >&2
}

# pi_done_line KEY: last progress line at 100 % (fancy only)
pi_done_line() {
    [ -n "$PI_FANCY" ] || return 0
    pi_spin_stop
    pi_progress_line "$PI_SYM_OK" "$(t "$1")" 100
}

# Status lines, indented below the step: pi_ok / pi_warn / pi_info KEY [ARGS…] on stdout, pi_error_line TEXT on stderr
pi_ok() { pi_spin_stop; printf '  %s%s%s %s\n' "$PI_C_GREEN" "$PI_SYM_OK" "$PI_C_RESET" "$(t "$@")"; }
pi_warn() { pi_spin_stop; printf '  %s%s%s %s\n' "$PI_C_YELLOW" "$PI_SYM_WARN" "$PI_C_RESET" "$(t "$@")"; }
pi_info() { pi_spin_stop; printf '  %s\n' "$(t "$@")"; }
pi_error_line() {
    pi_spin_stop
    if [ -n "$PI_FANCY" ]; then
        printf '\n  %s%s %s%s\n' "$PI_C_RED" "$PI_SYM_ERR" "$1" "$PI_C_RESET" >&2
    else
        printf '%s\n' "$1" >&2
    fi
}

# pi_title TEXT: heading of a question (stderr)
pi_title() { pi_spin_stop; printf '\n%s%s %s%s\n' "$PI_C_CYAN" "$PI_SYM_TITLE" "$1" "$PI_C_RESET" >&2; }

# pi_box TITLE LABEL VALUE [LABEL VALUE…]: summary box on stdout, open on the right so that long values never
# break the frame; an empty LABEL continues the previous row
pi_box() {
    local title="$1" w width=0 i
    shift
    local fields=("$@")
    w="$(pi_width)"
    for ((i = 0; i < ${#fields[@]}; i += 2)); do [ "${#fields[i]}" -le "$width" ] || width="${#fields[i]}"; done
    printf '\n%s%s %s%s%s%s %s%s\n' "$PI_C_GREEN" "$PI_BOX_TOP" "$PI_C_RESET" "$PI_C_BOLD" "$title" "$PI_C_RESET$PI_C_GREEN" \
        "$(pi_repeat "$PI_LINE" $((w - 5 - ${#title})))" "$PI_C_RESET"
    for ((i = 0; i < ${#fields[@]}; i += 2)); do
        printf '%s%s%s  %s%-*s%s  %s\n' "$PI_C_GREEN" "$PI_BOX_SIDE" "$PI_C_RESET" "$PI_C_DIM" "$width" "${fields[i]}" "$PI_C_RESET" "${fields[i + 1]}"
    done
    printf '%s%s%s%s\n' "$PI_C_GREEN" "$PI_BOX_BOTTOM" "$(pi_repeat "$PI_LINE" $((w - 3)))" "$PI_C_RESET"
}

# pi_number N TEXT: numbered item "  N. text", wrapped to the layout width (stdout)
pi_number() {
    local w
    w="$(pi_width)"
    printf '%s\n' "$2" | fold -s -w $((w - 6)) | sed "1s/^/  $1. /; 2,\$s/^/     /"
}

# Spinner (fancy and a real terminal on stderr only): pi_spin_start TEXT, pi_spin_stop [ok|error TEXT]
pi_spin_start() {
    pi_spin_stop
    [ -n "$PI_FANCY" ] && [ -t 2 ] || return 0
    local text="$1"
    printf '\e[?25l' >&2
    PI_CURSOR_HIDDEN=1
    (
        trap 'exit 0' TERM
        i=0
        while :; do
            printf '\r\e[K  %s%s%s %s' "$PI_C_CYAN" "${PI_SPIN_FRAMES[i % ${#PI_SPIN_FRAMES[@]}]}" "$PI_C_RESET" "$text" >&2
            i=$((i + 1))
            sleep 0.1
        done
    ) &
    PI_SPIN_PID=$!
}
pi_spin_stop() {
    if [ -n "$PI_SPIN_PID" ]; then
        kill "$PI_SPIN_PID" 2>/dev/null || true
        wait "$PI_SPIN_PID" 2>/dev/null || true
        PI_SPIN_PID=""
        printf '\r\e[K' >&2
    fi
    if [ -n "$PI_CURSOR_HIDDEN" ]; then printf '\e[?25h' >&2; PI_CURSOR_HIDDEN=""; fi
    case "${1:-}" in
        ok) printf '  %s%s%s %s\n' "$PI_C_GREEN" "$PI_SYM_OK" "$PI_C_RESET" "$2" >&2 ;;
        error) printf '  %s%s %s%s\n' "$PI_C_RED" "$PI_SYM_ERR" "$2" "$PI_C_RESET" >&2 ;;
    esac
}

# pi_ui_end: restore the terminal (spinner off, cursor visible; every coloured print resets its colour itself); for the EXIT trap of both scripts
pi_ui_end() { pi_spin_stop; }

# pi_log_ready: installer log PI_LOG (0600) usable? Created once with a header line.
pi_log_ready() {
    [ -n "$PI_LOG" ] || return 1
    [ -z "$PI_LOG_OK" ] || return 0
    { install -d -m 755 "$(dirname "$PI_LOG")" && touch "$PI_LOG" && chmod 600 "$PI_LOG"; } 2>/dev/null || return 1
    printf '\n==== %s %s\n' "$(date '+%F %T' 2>/dev/null)" "${0##*/}" >> "$PI_LOG" 2>/dev/null || return 1
    PI_LOG_OK=1
}

# pi_run LABEL COMMAND…: run a long command. Fancy: output into PI_LOG, spinner with LABEL, then ✓ or ✗ with the
# last lines of the log. Plain (or no usable log): LABEL as a line, output inline as before. Exit status of COMMAND.
pi_run() {
    local label="$1" rc=0
    shift
    if [ -z "$PI_FANCY" ] || ! pi_log_ready; then
        pi_spin_stop
        printf '  %s %s\n' "$PI_SYM_DOT" "$label" >&2
        "$@" || rc=$?
        return "$rc"
    fi
    printf -- '---- %s\n' "$label" >> "$PI_LOG"
    pi_spin_start "$label"
    "$@" >> "$PI_LOG" 2>&1 || rc=$?
    if [ "$rc" = 0 ]; then
        pi_spin_stop ok "$label"
    else
        pi_spin_stop error "$label"
        printf '    %s%s%s\n' "$PI_C_DIM" "$(t run_error "$PI_LOG")" "$PI_C_RESET" >&2
        tail -n 15 "$PI_LOG" | sed "s/^/    /" >&2
    fi
    return "$rc"
}

# ---------------------------------------------------------------- Questions (FD 3)
PI_TTY_OFFEN=
pi_interactive() {
    [ -n "${PAKT_TTY:-}" ] && return 0
    [ -t 1 ] && { : < /dev/tty; } 2>/dev/null
}
pi_tty_open() {
    [ -n "$PI_TTY_OFFEN" ] && return 0
    exec 3< "${PAKT_TTY:-/dev/tty}" || return 1
    PI_TTY_OFFEN=1
}
pi_tty_close() {
    exec 3<&-
    PI_TTY_OFFEN=
}
# Read one line from FD 3 into variable $1; end of file -> exit 130. A running spinner is stopped first, so the
# prompt stays readable.
pi_read() {
    local _line=
    pi_spin_stop
    pi_tty_open || exit 130
    if ! IFS= read -r -u 3 _line && [ -z "$_line" ]; then
        echo >&2
        exit 130
    fi
    printf -v "$1" '%s' "$_line"
}

# pi_ask VAR TEXT DEFAULT [CHECK_FUNCTION [DISPLAY]]   (DISPLAY: text shown for the default, e.g. masked)
# Prompts are printed without colours and always end in ": " (readable, and expect patterns can match them).
pi_ask() {
    local _var="$1" _text="$2" _default="$3" _check="${4:-}" _display="${5:-$3}" _answer
    while true; do
        if [ -n "$_default" ]; then
            printf '%s   [%s]: ' "$_text" "$_display" >&2
        else
            printf '%s: ' "$_text" >&2
        fi
        pi_read _answer
        [ -n "$_answer" ] || _answer="$_default"
        if [ -z "$_check" ] || "$_check" "$_answer"; then
            printf -v "$_var" '%s' "$_answer"
            return 0
        fi
    done
}

# pi_choice VAR TEXT DEFAULT OPTION1 OPTION2 ...  (answer: number or value; default: value)
pi_choice() {
    local _var="$1" _text="$2" _default="$3" _answer _i _opt
    shift 3
    local _options=("$@")
    while true; do
        pi_title "$_text"
        for _i in "${!_options[@]}"; do
            printf '  %s%d)%s %s\n' "$PI_C_CYAN" $((_i + 1)) "$PI_C_RESET" "${_options[$_i]}" >&2
        done
        printf '[%s]: ' "$_default" >&2
        pi_read _answer
        [ -n "$_answer" ] || _answer="$_default"
        if [[ "$_answer" =~ ^[0-9]+$ ]] && [ "$_answer" -ge 1 ] && [ "$_answer" -le "${#_options[@]}" ]; then
            printf -v "$_var" '%s' "${_options[$((_answer - 1))]}"
            return 0
        fi
        for _opt in "${_options[@]}"; do
            if [ "$_answer" = "$_opt" ]; then printf -v "$_var" '%s' "$_opt"; return 0; fi
        done
        pi_message choice_invalid "$_answer"
    done
}

# pi_yes_no VAR TEXT j|n  -> VAR = yes | nein
pi_yes_no() {
    local _var="$1" _text="$2" _default="$3" _answer _hint
    if [ "$_default" = n ]; then _hint="$(t yes_no_n)"; else _hint="$(t yes_no_j)"; fi
    while true; do
        printf '%s   %s: ' "$_text" "$_hint" >&2
        pi_read _answer
        [ -n "$_answer" ] || _answer="$_default"
        case "${_answer,,}" in
            j | ja | y | yes) printf -v "$_var" yes; return 0 ;;
            n | nein | no) printf -v "$_var" no; return 0 ;;
        esac
        pi_message yes_no_invalid
    done
}

# ---------------------------------------------------------------- Checks
pi_fqdn_ok() {
    local n="${1:-}"
    if [ "${#n}" -le 253 ] \
        && [[ "$n" =~ ^([a-z0-9]([a-z0-9-]*[a-z0-9])?\.)+[a-z0-9]([a-z0-9-]*[a-z0-9])?$ ]] \
        && ! [[ "$n" =~ ^[0-9.]+$ ]]; then
        return 0
    fi
    pi_message fqdn_invalid "$n"
    return 1
}

pi_port_ok() {
    local n="${1:-}"
    if [[ "$n" =~ ^[1-9][0-9]{0,4}$ ]] && [ "$n" -le 65535 ]; then return 0; fi
    pi_message port_invalid "$n"
    return 1
}

pi_age_ok() {
    [[ "${1:-}" =~ ^age1[0-9a-z]{58}$ ]] && return 0
    pi_message age_invalid
    return 1
}

# pi_age_generate IMAGE: new age key pair from the backup image; only sets the variables PI_AGE_PUBLIC and
# PI_AGE_SECRET (never a file, never a log, never output).
pi_age_generate() {
    local _off _pub _secret
    PI_AGE_PUBLIC="" PI_AGE_SECRET=""
    # age-keygen also writes the public key to stderr.
    _off="$("${PI_DOCKER:-docker}" run --rm --network none --log-driver none --entrypoint age-keygen "$1" 2>&1)" || { _off=""; return 1; }
    _secret="$(printf '%s\n' "$_off" | tr -d '\r' | grep -E '^AGE-SECRET-KEY-1[0-9A-Z]+$' | head -n 1 || true)"
    _pub="$(printf '%s\n' "$_off" | sed -n 's/.*public key: \(age1[0-9a-z]*\).*/\1/p' | head -n 1)"
    _off=""
    [ -n "$_secret" ] && pi_age_ok "$_pub" 2>/dev/null || return 1
    PI_AGE_PUBLIC="$_pub" PI_AGE_SECRET="$_secret"
}

# Box with the secret key on the terminal (FD 4, never stderr or stdout, which might be recorded), confirmed with the
# last four characters (after three wrong attempts it is shown again), then the screen is cleared and PI_AGE_SECRET is
# discarded. With PAKT_TTY (tests) the output goes to /dev/null, in a test run (PI_ROOT) to PAKT_TTY_AUS.
pi_age_show_and_confirm() {
    local _target="" _end="${PI_AGE_SECRET: -4}" _answer _i _rule _title _width="${#PI_AGE_SECRET}"
    pi_spin_stop
    # PAKT_TTY_AUS only applies to a test run (PAKT_TTY and PI_ROOT ≠ /), never to a real environment.
    if [ -n "${PAKT_TTY:-}" ]; then
        _target=/dev/null
        if [ -n "${PI_ROOT:-}" ] && [ "$PI_ROOT" != / ] && [ -n "${PAKT_TTY_AUS:-}" ]; then _target="$PAKT_TTY_AUS"; fi
    else
        _target=/dev/tty
    fi
    exec 4> "$_target" || return 1
    printf -v _rule '%*s' $((_width + 2)) ''
    _rule="${_rule// /-}"
    _title="$(t age_box_title)"
    while true; do
        {
            printf '\n+%s+\n| %s%*s |\n+%s+\n' "$_rule" "$_title" $((_width - ${#_title})) '' "$_rule"
            printf '| %s |\n+%s+\n\n' "$PI_AGE_SECRET" "$_rule"
            t age_note | fold -s -w $((_width + 4))
            printf '\n\n'
        } >&4
        for _i in 1 2 3; do
            printf '%s: ' "$(t age_letzte4)" >&4
            pi_read _answer
            _answer="${_answer//[[:space:]]/}"
            if [ "$_answer" = "$_end" ]; then break 2; fi
            printf '%s\n' "$(t age_wrong)" >&4
        done
    done
    # Clear the screen and the terminal's scrollback buffer
    if [ -z "${PAKT_TTY:-}" ]; then printf '\033[3J\033[H\033[2J' >&4; fi
    exec 4>&-
    unset PI_AGE_SECRET
}

pi_proxy_ok() {
    # No " ' \ $ or spaces (they break apt.conf, systemd, Compose), at most one @ (credentials)
    local q="'" re
    re='^https?://([^@/[:space:]"\\$'"$q"']+@)?[^@/[:space:]"\\$'"$q"']+/?$'
    [[ "${1:-}" =~ $re ]] && return 0
    pi_message proxy_invalid "$(pi_proxy_maske "${1:-}")"
    return 1
}

# pi_proxy_maske URL: replace the password in the credentials with *** (for output)
pi_proxy_maske() { printf '%s' "${1:-}" | sed -E 's#^([a-z]+://[^:/@]+):.*@#\1:***@#'; }

# Root for system paths (tests: PI_ROOT)
pi_root() {
    local r="${PI_ROOT:-}"
    [ "$r" != / ] || r=""
    printf '%s' "${r%/}"
}

# Addresses of the apt sources (root PI_APT_DIR, default /etc/apt: sources.list, *.list, *.sources) as
# scheme://host[:port], without credentials and path, without duplicates. Scheme and port stay as apt uses them
# (e.g. http://mirror.corp.example or apt-cacher-ng on http://aptcache:3142).
pi_apt_targets() {
    local apt="${PI_APT_DIR:-$(pi_root)/etc/apt}" f
    {
        for f in "$apt/sources.list" "$apt"/sources.list.d/*.list; do
            [ -f "$f" ] || continue
            # || true: a file without a deb line (Ubuntu 24.04: sources.list with only a comment) would abort under set -e
            { grep -hE '^[[:space:]]*deb(-src)?[[:space:]]' "$f" || true; } | sed -E 's/\[[^]]*\]//g' | awk '{print $2}'
        done
        for f in "$apt"/sources.list.d/*.sources; do
            [ -f "$f" ] || continue
            sed -n 's/^URIs:[[:space:]]*//p' "$f" | tr -s '[:space:]' '\n'
        done
    } | sed -nE 's#^(https?)://([^/@]+@)?([A-Za-z0-9._-]+)(:[0-9]+)?(/.*)?$#\1://\3\4#p' | awk '!seen[$0]++'
}

# pi_targets_determine [DOCKER_MISSING] [IMAGE]: addresses to check (scheme://host[:port]), one per line, no duplicates.
# apt sources with their own scheme; Docker Hub, download.docker.com and registries always via HTTPS.
pi_targets_determine() {
    local docker_missing="${1:-}" image="${2:-}" first
    {
        pi_apt_targets
        printf 'https://%s\n' registry-1.docker.io auth.docker.io production.cloudflare.docker.com
        [ -z "$docker_missing" ] || echo https://download.docker.com
        if [ -n "$image" ]; then
            first="${image%%/*}"
            if [ "$first" != "$image" ] && [[ "$first" == *.* || "$first" == *:* || "$first" == localhost ]]; then
                echo "https://$first"
            fi
            echo https://gcr.io
        fi
    } | awk '!seen[$0]++'
}

# pi_target_display TARGET: for lists without "https://" (http:// and ports stay visible)
pi_target_display() { printf '%s' "${1#https://}"; }

# pi_reachable TARGET [PROXY] [CA]: TARGET = scheme://host[:port] (without a scheme: https). Exit 0 reachable (any HTTP
# response, including an error status), 60 certificate error, otherwise 1
pi_reachable() {
    local target="$1" proxy="${2:-}" ca="${3:-}" rc=0 args=(-sS --max-time 10 -o /dev/null)
    [[ "$target" == *://* ]] || target="https://$target"
    [ -z "$ca" ] || args+=(--cacert "$ca")
    if [ -n "$proxy" ]; then
        # Via the environment instead of an argument: credentials stay out of the process list (curl uses http_proxy for http://)
        http_proxy="$proxy" https_proxy="$proxy" "${PI_CURL:-curl}" "${args[@]}" "$target/" >/dev/null 2>&1 || rc=$?
    else
        "${PI_CURL:-curl}" "${args[@]}" --noproxy '*' "$target/" >/dev/null 2>&1 || rc=$?
    fi
    case "$rc" in 0) return 0 ;; 60) return 60 ;; *) return 1 ;; esac
}

# pi_contains VALUE LIST…: exit 0 if VALUE is in the list
pi_contains() {
    local w="$1" x
    shift
    for x in "$@"; do [ "$x" != "$w" ] || return 0; done
    return 1
}

# pi_network_check PROXY CA TARGET…: connectivity check for the loader and server-setup.sh. With a proxy, apt
# sources are tried directly first (internal mirrors are often not reachable through the proxy); they then get DIRECT
# in the apt configuration. Sets PI_NETWORK_MISSING (unreachable targets), PI_NETWORK_OK (reachable targets),
# PI_NETWORK_ONLY_TLS (1 if all failures are certificate errors) and PI_NETWORK_DIRECT (hosts of directly reachable apt
# sources, only with a proxy). Shows a spinner while it runs.
pi_network_check() {
    local proxy="$1" ca="$2" z rc host apt=()
    shift 2
    PI_NETWORK_MISSING=() PI_NETWORK_OK=() PI_NETWORK_ONLY_TLS=1 PI_NETWORK_DIRECT=()
    [ -z "$proxy" ] || mapfile -t apt < <(pi_apt_targets)
    pi_spin_start "$(t network_check $#)"
    for z in "$@"; do
        rc=0
        if [ -n "$proxy" ] && pi_contains "$z" "${apt[@]}" && pi_reachable "$z" "" "$ca"; then
            host="${z#*://}" host="${host%%:*}"
            pi_contains "$host" "${PI_NETWORK_DIRECT[@]}" || PI_NETWORK_DIRECT+=("$host")
        else
            pi_reachable "$z" "$proxy" "$ca" || rc=$?
        fi
        if [ "$rc" = 0 ]; then
            PI_NETWORK_OK+=("$z")
        else
            PI_NETWORK_MISSING+=("$z")
            [ "$rc" = 60 ] || PI_NETWORK_ONLY_TLS=0
        fi
    done
    pi_spin_stop
}

# pi_network_list: result of pi_network_check as "✓ host   ✗ host …", wrapped to the layout width (stderr)
pi_network_list() {
    local w line="" length=0 entry display z l
    w=$(($(pi_width) - 6))
    for z in "${PI_NETWORK_OK[@]/#/+}" "${PI_NETWORK_MISSING[@]/#/-}"; do
        display="$(pi_target_display "${z:1}")"
        if [ "${z:0:1}" = + ]; then
            entry="$PI_C_GREEN$PI_SYM_OK$PI_C_RESET $display"
        else
            entry="$PI_C_RED$PI_SYM_ERR$PI_C_RESET $display"
        fi
        l=$((2 + ${#display}))
        if [ "$length" -gt 0 ] && [ $((length + 3 + l)) -gt "$w" ]; then
            printf '      %s\n' "$line" >&2
            line="" length=0
        fi
        if [ "$length" -gt 0 ]; then line+="   "; length=$((length + 3)); fi
        line+="$entry" length=$((length + l))
    done
    [ -z "$line" ] || printf '      %s\n' "$line" >&2
}

# pi_apt_proxy_inhalt PROXY [HOST…]: apt configuration for the proxy; the given hosts are reached directly (DIRECT)
pi_apt_proxy_inhalt() {
    local proxy="$1" h
    shift
    printf 'Acquire::http::Proxy "%s";\nAcquire::https::Proxy "%s";\n' "$proxy" "$proxy"
    for h in "$@"; do printf 'Acquire::http::Proxy::%s "DIRECT";\nAcquire::https::Proxy::%s "DIRECT";\n' "$h" "$h"; done
}

# Docker daemon: the drop-in only points to an environment file (0600). The proxy address (possibly with a password) is
# never in the drop-in, because systemd makes Environment= of services readable for all users via D-Bus.
pi_docker_dropin_inhalt() { printf '[Service]\nEnvironmentFile=/etc/pakt/docker-proxy.env\n'; }
pi_docker_env_inhalt() { printf 'HTTP_PROXY=%s\nHTTPS_PROXY=%s\nNO_PROXY=localhost,127.0.0.1\n' "$1" "$1"; }
pi_docker_dropin_file() { printf '%s/etc/systemd/system/docker.service.d/pakt-proxy.conf' "$(pi_root)"; }
pi_docker_env_file() { printf '%s/etc/pakt/docker-proxy.env' "$(pi_root)"; }
# Exit 0 if the drop-in and the environment file already exist with exactly this content
pi_docker_dropin_current() {
    local d v
    d="$(pi_docker_dropin_file)" v="$(pi_docker_env_file)"
    [ -f "$d" ] && [ -f "$v" ] && [ "$(cat "$d")" = "$(pi_docker_dropin_inhalt)" ] && [ "$(cat "$v")" = "$(pi_docker_env_inhalt "$1")" ]
}
pi_ca_file() { printf '%s/usr/local/share/ca-certificates/pakt-proxy-ca.crt' "$(pi_root)"; }
# Exit 0 if exactly this CA is already in the system store
pi_ca_current() { cmp -s "$1" "$(pi_ca_file)"; }

# pi_proxy_files PROXY [DIRECT…]: apt configuration (DIRECT: hosts of apt sources without the proxy), Docker drop-in
# and environment file (without a restart); files containing the address are 0600
pi_proxy_files() {
    local proxy="$1" r conf dropin v
    shift
    r="$(pi_root)"
    conf="$r/etc/apt/apt.conf.d/95pakt-proxy"
    install -d "$r/etc/apt/apt.conf.d"
    ( umask 077; pi_apt_proxy_inhalt "$proxy" "$@" > "$conf" )
    chmod 600 "$conf"
    v="$(pi_docker_env_file)"
    install -d "$(dirname "$v")"
    ( umask 077; pi_docker_env_inhalt "$proxy" > "$v" )
    chmod 600 "$v"
    dropin="$(pi_docker_dropin_file)"
    install -d "$(dirname "$dropin")"
    pi_docker_dropin_inhalt > "$dropin"
}

# pi_ca_insert CA: certificate into the system store (used by apt, curl and the Docker daemon)
pi_ca_insert() {
    install -d "$(dirname "$(pi_ca_file)")"
    install -m 644 "$1" "$(pi_ca_file)"
    update-ca-certificates >/dev/null
}

# pi_proxy_env ENV_FILE PROXY CA FQDN: values for the Pakt service; PROXY or CA may be empty (CA copy to tls/ next to .env)
pi_proxy_env() {
    local file="$1" proxy="$2" ca="$3" fqdn="$4" target
    if [ -n "$proxy" ]; then
        pi_env_set "$file" PAKT_PROXY "$proxy"
        pi_env_set "$file" PAKT_NO_PROXY "db,pakt,caddy,backup,localhost,127.0.0.1,$fqdn"
    fi
    [ -n "$ca" ] || return 0
    target="$(dirname "$file")/tls/proxy-ca.pem"
    install -d "$(dirname "$target")"
    [ "$(realpath -m -- "$ca")" = "$(realpath -m -- "$target")" ] || install -m 644 "$ca" "$target"
    pi_env_set "$file" PAKT_SSL_CERT_FILE /etc/pakt/tls/proxy-ca.pem
}

# pi_pem_pair_ok CRT KEY: both readable, certificate parseable, public keys identical
pi_pem_pair_ok() {
    local crt="${1:-}" key="${2:-}" a b
    if [ ! -r "$crt" ] || ! openssl x509 -in "$crt" -noout 2>/dev/null; then
        pi_message pem_unreadable "$crt"
        return 1
    fi
    if [ -r "$key" ] && grep -q 'ENCRYPTED' "$key" 2>/dev/null; then
        pi_message pem_encrypted
        return 1
    fi
    # -passin pass: and </dev/null: openssl must never ask for a passphrase
    if [ ! -r "$key" ] || ! b="$(openssl pkey -passin pass: -in "$key" -pubout 2>/dev/null </dev/null)" || [ -z "$b" ]; then
        pi_message pem_unreadable "$key"
        return 1
    fi
    a="$(openssl x509 -in "$crt" -pubkey -noout 2>/dev/null | openssl pkey -pubin -pubout 2>/dev/null)"
    if [ -z "$a" ] || [ "$a" != "$b" ]; then
        pi_message pem_fits_not
        return 1
    fi
}

# pi_pem_name_ok CRT FQDN: the SAN contains the name or a matching *. pattern (warning only)
pi_pem_name_ok() {
    local crt="${1:-}" name="${2:-}" san entry
    san="$(openssl x509 -in "$crt" -noout -ext subjectAltName 2>/dev/null | tr ',' '\n' | sed -n 's/^[[:space:]]*DNS://p')"
    while IFS= read -r entry; do
        [ -n "$entry" ] || continue
        [ "$entry" = "$name" ] && return 0
        # A wildcard covers exactly one level
        case "$entry" in
            \*.*) [ "${name#*.}" = "${entry#\*.}" ] && [ "${name%%.*}" != "$name" ] && return 0 ;;
        esac
    done <<< "$san"
    pi_message pem_name_missing "$name"
    return 1
}

# ---------------------------------------------------------------- Ports
# pi_port_busy N: exit 0 if in use; prints the process name (if visible)
pi_port_busy() {
    local output
    # shellcheck disable=SC2086
    output="$(${PI_SS:-ss} -ltnpH "sport = :$1" 2>/dev/null)"
    [ -n "$output" ] || return 1
    printf '%s\n' "$output" | sed -n '1s/.*users:(("\([^"]*\)".*/\1/p'
    return 0
}

# pi_port_suggestion: first free port out of 8443 9443 ... 20443
pi_port_suggestion() {
    local p
    for p in 8443 9443 10443 11443 12443 13443 14443 15443 16443 17443 18443 19443 20443; do
        pi_port_busy "$p" >/dev/null || { echo "$p"; return 0; }
    done
    pi_message port_no_free
    return 1
}

# ---------------------------------------------------------------- .env
# pi_env_set FILE NAME VALUE: replace the line(s) NAME=… or append one (value without a newline). Pure bash: the
# value (e.g. a proxy with a password) never appears in an argument list. New file in the same folder (0600), then mv
# with the previous permissions.
pi_env_set() {
    local file="$1" name="$2" value="$3" tmp line mode found=""
    if [ ! -f "$file" ]; then
        printf '%s=%s\n' "$name" "$value" >> "$file"
        return 0
    fi
    mode="$(stat -c %a -- "$file")"
    tmp="$(mktemp "$(dirname -- "$file")/.env-neu.XXXXXX")"
    while IFS= read -r line || [ -n "$line" ]; do
        if [[ "$line" == "$name="* ]]; then
            printf '%s=%s\n' "$name" "$value"
            found=1
        else
            printf '%s\n' "$line"
        fi
    done < "$file" > "$tmp"
    [ -n "$found" ] || printf '%s=%s\n' "$name" "$value" >> "$tmp"
    chmod "$mode" "$tmp"
    mv -f -- "$tmp" "$file"
}

pi_env_value() { sed -n "s/^$2=//p" "$1" 2>/dev/null | head -n 1; }
