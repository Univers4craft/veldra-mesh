//! Annuaire : qui est joignable, sur quel service, et qui est en ligne.
//!
//! Les utilisateurs de ce PC s'y inscrivent par l'API locale ; ceux des autres
//! PC arrivent par les échanges entre services. Rien n'est écrit sur le disque.

use std::collections::HashMap;
use std::net::SocketAddrV4;

use serde::Serialize;
use veldra_core::messaging::Presence;

/// Un service distant qu'on n'a plus entendu depuis ce délai est hors ligne.
const SILENT_AFTER: u64 = 10 * 60;
/// L'application envoie un signe de vie chaque minute ; au-delà, hors ligne.
const LOCAL_SILENT_AFTER: u64 = 3 * 60;

/// Comment joindre le service d'un utilisateur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// Sur ce PC.
    Local,
    /// Service joignable à cette adresse.
    Direct(SocketAddrV4),
}

struct Entry {
    presence: Presence,
    route: Route,
    online: bool,
    seen: u64,
}

/// Ce que l'application affiche d'un utilisateur.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Person {
    pub user: String,
    pub pseudo: String,
    pub room: String,
    pub online: bool,
    pub local: bool,
    /// Joint seulement par un relais Iroh (box fermée, CGNAT).
    pub relayed: bool,
}

#[derive(Default)]
pub struct Directory {
    entries: HashMap<String, Entry>,
}

impl Directory {
    /// Inscrit (ou rafraîchit) un utilisateur de ce PC. La présence doit
    /// déjà avoir été vérifiée.
    pub fn set_local(&mut self, presence: Presence, online: bool, now: u64) {
        let user = presence.user.clone();
        self.entries.insert(
            user,
            Entry {
                presence,
                route: Route::Local,
                online,
                seen: now,
            },
        );
    }

    /// Range les utilisateurs annoncés par un autre service. Un utilisateur
    /// de ce PC n'est jamais remplacé par une annonce venue d'ailleurs.
    pub fn merge_remote(
        &mut self,
        route: SocketAddrV4,
        users: impl IntoIterator<Item = (Presence, bool)>,
        now: u64,
    ) {
        for (presence, online) in users {
            if let Some(e) = self.entries.get(&presence.user) {
                // La route n'est pas signée : c'est l'adresse de qui a donné
                // la présence. Une présence déjà connue ne change donc de
                // route que si elle est plus récente ; sinon n'importe qui
                // pourrait la republier telle quelle depuis son adresse et
                // recevoir le courrier de cet utilisateur.
                let newer = presence.expires > e.presence.expires;
                let refresh =
                    presence.expires == e.presence.expires && e.route == Route::Direct(route);
                if e.route == Route::Local || !(newer || refresh) {
                    continue;
                }
            }
            let user = presence.user.clone();
            self.entries.insert(
                user,
                Entry {
                    presence,
                    route: Route::Direct(route),
                    online,
                    seen: now,
                },
            );
        }
    }

    /// Oublie les présences expirées et éteint ce qui ne donne plus signe de vie.
    pub fn prune(&mut self, now: u64) {
        self.entries.retain(|_, e| e.presence.expires > now);
        for e in self.entries.values_mut() {
            let limit = match e.route {
                Route::Local => LOCAL_SILENT_AFTER,
                Route::Direct(_) => SILENT_AFTER,
            };
            if now.saturating_sub(e.seen) > limit {
                e.online = false;
            }
        }
    }

    /// Utilisateurs d'autres PC en ligne.
    pub fn online_remote(&self) -> usize {
        self.entries
            .values()
            .filter(|e| e.online && e.route != Route::Local)
            .count()
    }

    pub fn people(&self) -> Vec<Person> {
        let mut list: Vec<Person> = self
            .entries
            .values()
            .map(|e| Person {
                user: e.presence.user.clone(),
                pseudo: e.presence.pseudo.clone(),
                room: e.presence.room.clone(),
                online: e.online,
                local: e.route == Route::Local,
                relayed: match e.route {
                    Route::Direct(addr) => crate::quic::is_relayed(addr),
                    Route::Local => false,
                },
            })
            .collect();
        list.sort_by_key(|p| p.pseudo.to_lowercase());
        list
    }

    /// Présences des utilisateurs de ce PC, à annoncer aux autres services.
    pub fn local(&self) -> Vec<(Presence, bool)> {
        self.entries
            .values()
            .filter(|e| e.route == Route::Local)
            .map(|e| (e.presence.clone(), e.online))
            .collect()
    }

    pub fn is_local(&self, user: &str) -> bool {
        self.entries
            .get(user)
            .is_some_and(|e| e.route == Route::Local)
    }

    /// Salons où un utilisateur de ce PC est en ligne.
    pub fn local_rooms(&self) -> Vec<String> {
        let mut rooms: Vec<String> = self
            .entries
            .values()
            .filter(|e| e.route == Route::Local && e.online)
            .map(|e| e.presence.room.clone())
            .collect();
        rooms.sort();
        rooms.dedup();
        rooms
    }

    /// Service d'un utilisateur : sa clé de nœud et sa route.
    pub fn node_of(&self, user: &str) -> Option<(String, Route)> {
        self.entries
            .get(user)
            .map(|e| (e.presence.node.clone(), e.route))
    }

    /// Autres services où quelqu'un est en ligne dans ce salon (un seul envoi
    /// par service, même s'il héberge plusieurs comptes).
    pub fn remote_nodes_in(&self, room: &str) -> Vec<String> {
        let mut nodes: Vec<String> = self
            .entries
            .values()
            .filter(|e| e.online && e.presence.room == room && e.route != Route::Local)
            .map(|e| e.presence.node.clone())
            .collect();
        nodes.sort();
        nodes.dedup();
        nodes
    }

    /// Autres services où quelqu'un est en ligne, quel que soit son salon.
    pub fn online_remote_nodes(&self) -> Vec<String> {
        let mut nodes: Vec<String> = self
            .entries
            .values()
            .filter(|e| e.online && e.route != Route::Local)
            .map(|e| e.presence.node.clone())
            .collect();
        nodes.sort();
        nodes.dedup();
        nodes
    }

    /// Adresses des autres services connus (y compris ceux qui se sont
    /// annoncés d'eux-mêmes sans être passés par le rendez-vous).
    pub fn remote_routes(&self) -> Vec<SocketAddrV4> {
        self.entries
            .values()
            .filter_map(|e| match e.route {
                Route::Direct(addr) => Some(addr),
                Route::Local => None,
            })
            .collect()
    }

    /// Adresse connue d'un service distant.
    pub fn route_of_node(&self, node: &str) -> Option<Route> {
        self.entries
            .values()
            .filter(|e| e.presence.node == node)
            .max_by_key(|e| e.seen)
            .map(|e| e.route)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use veldra_core::Identity;

    const NOW: u64 = 1_800_000_000;

    fn presence(id: &Identity, pseudo: &str, room: &str, node: &str) -> Presence {
        Presence::new(id, pseudo, room, node, NOW)
    }

    #[test]
    fn local_one_is_not_replaced_by_an_announcement() {
        let alice = Identity::generate();
        let mut d = Directory::default();
        d.set_local(presence(&alice, "alice", "fr", &"aa".repeat(32)), true, NOW);
        let addr: SocketAddrV4 = "1.2.3.4:47812".parse().unwrap();
        d.merge_remote(
            addr,
            [(presence(&alice, "alice", "fr", &"bb".repeat(32)), true)],
            NOW,
        );
        assert!(d.is_local(&alice.public_key_hex()));
        assert_eq!(
            d.node_of(&alice.public_key_hex()).unwrap().0,
            "aa".repeat(32)
        );
    }

    #[test]
    fn presence_republished_elsewhere_does_not_divert_the_route() {
        let bob = Identity::generate();
        let node = "bb".repeat(32);
        let mut d = Directory::default();
        let real: SocketAddrV4 = "1.2.3.4:47812".parse().unwrap();
        let thief: SocketAddrV4 = "5.6.7.8:47812".parse().unwrap();
        let p = presence(&bob, "bob", "fr", &node);
        d.merge_remote(real, [(p.clone(), true)], NOW);
        // La même présence, republiée telle quelle par un autre : refusée.
        d.merge_remote(thief, [(p.clone(), true)], NOW);
        assert_eq!(d.route_of_node(&node), Some(Route::Direct(real)));
        // Le vrai service la redonne : signe de vie accepté.
        d.merge_remote(real, [(p, true)], NOW + 60);
        assert_eq!(d.route_of_node(&node), Some(Route::Direct(real)));
        // Une présence plus récente peut changer d'adresse (nouvelle box).
        let moved: SocketAddrV4 = "9.9.9.9:47812".parse().unwrap();
        let newer = Presence::new(&bob, "bob", "fr", &node, NOW + 120);
        d.merge_remote(moved, [(newer, true)], NOW + 120);
        assert_eq!(d.route_of_node(&node), Some(Route::Direct(moved)));
    }

    #[test]
    fn rooms_and_silence() {
        let (alice, bob, carol) = (
            Identity::generate(),
            Identity::generate(),
            Identity::generate(),
        );
        let mut d = Directory::default();
        let addr: SocketAddrV4 = "1.2.3.4:47812".parse().unwrap();
        d.merge_remote(
            addr,
            [
                (presence(&alice, "alice", "fr", &"aa".repeat(32)), true),
                (presence(&bob, "bob", "fr", &"aa".repeat(32)), true),
                (presence(&carol, "carol", "en", &"cc".repeat(32)), true),
            ],
            NOW,
        );
        assert_eq!(d.remote_nodes_in("fr"), vec!["aa".repeat(32)]);
        let dave = Identity::generate();
        d.set_local(presence(&dave, "dave", "fr", &"dd".repeat(32)), true, NOW);
        assert_eq!(d.online_remote(), 3, "ce PC n'est pas compté");
        d.prune(NOW + SILENT_AFTER + 1);
        assert!(d.remote_nodes_in("fr").is_empty());
        assert_eq!(d.online_remote(), 0);
        assert_eq!(d.people().len(), 4);
    }
}
