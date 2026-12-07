use crate::coaches::Coach;
use crate::errors::Error;
use crate::injuries::Injury;
use crate::players::{Player, PlayerType};
use crate::positions::Position;
use crate::rosters::{Roster, RosterDefinition, SpecialRule};
use crate::staffs::{Staff, StaffInformation};
use crate::translation::TypeName;
use crate::versions::Version;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

pub mod v5;
pub mod v5s3;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Team {
    pub id: i32,
    pub version: Version,
    pub roster: Roster,
    pub name: String,
    pub coach: Coach,
    pub treasury: i32,
    pub external_logo_url: Option<String>,
    pub staff: HashMap<Staff, u8>,
    pub players: Vec<(i32, Player)>,
    pub dedicated_fans: u8,
    pub under_creation: bool,
    pub in_offseason: bool,
}

impl PartialEq for Team {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Team {}

impl Hash for Team {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl Team {
    pub fn is_drafting(&self) -> bool {
        self.under_creation || self.in_offseason
    }

    pub fn initial_treasury(_version: &Version) -> i32 {
        1000000
    }

    pub fn minimum_players(_version: &Version) -> usize {
        11
    }

    pub fn maximum_players(_version: &Version) -> usize {
        16
    }

    pub fn remaining_available_players_number(&self) -> usize {
        Team::maximum_players(&self.version) - self.players.len()
    }

    pub fn roster_definition(&self) -> Option<RosterDefinition> {
        self.roster.definition(self.version)
    }

    pub fn roster_definition_for_next_version(&self) -> Option<RosterDefinition> {
        self.roster_for_next_version()?
            .definition(self.version.next()?)
    }

    pub fn roster_for_next_version(&self) -> Option<Roster> {
        match self.version.next()? {
            Version::V1 | Version::V2 | Version::V3 | Version::V4 | Version::V5 => None,
            Version::V5S3 => crate::rosters::v5s3::mapping_with_previous_version(&self.roster),
        }
    }

    pub fn staff_information(&self, staff: &Staff) -> Option<StaffInformation> {
        self.roster_definition()?.get_staff_information(&staff)
    }

    pub fn staff_quantity(&self, staff: &Staff) -> u8 {
        self.staff
            .get(&staff)
            .and_then(|&quantity| Some(quantity))
            .unwrap_or(0)
    }

    pub fn buy_staff(&mut self, staff: &Staff) -> Result<u8, Error> {
        let new_staff_quantity = self.staff_quantity(staff) + 1;
        let staff_maximum = self
            .staff_information(staff)
            .ok_or(Error::StaffNotInRoster)?
            .maximum;
        let staff_price = self
            .staff_information(staff)
            .ok_or(Error::StaffNotInRoster)?
            .price_for_team(&self);
        let treasury = self.treasury;

        if new_staff_quantity > staff_maximum {
            return Err(Error::StaffExceededMaximum);
        }

        if treasury < staff_price as i32 {
            return Err(Error::TreasuryExceeded);
        }

        self.staff.insert(*staff, new_staff_quantity);
        self.treasury = treasury - staff_price as i32;

        Ok(new_staff_quantity)
    }

    pub fn can_buy_staff(&self, staff: &Staff) -> bool {
        let Some(staff_information) = self.staff_information(staff) else {
            return false;
        };

        let current_staff_quantity = self.staff_quantity(staff);
        let staff_maximum = staff_information.maximum;
        let staff_price = staff_information.price_for_team(&self);
        let treasury = self.treasury;

        current_staff_quantity < staff_maximum && treasury >= staff_price as i32
    }

    pub fn can_remove_staff(&self, staff: &Staff) -> bool {
        self.staff_quantity(staff) > 0
    }

    pub fn remove_staff(&mut self, staff: &Staff) -> Result<u8, Error> {
        if !self.can_remove_staff(staff) {
            return Err(Error::StaffAlreadyAtMinimum);
        }

        let new_staff_quantity = self.staff_quantity(staff) - 1;
        self.staff.insert(*staff, new_staff_quantity);

        if self.is_drafting() {
            let staff_price = self
                .staff_information(staff)
                .ok_or(Error::StaffNotInRoster)?
                .price_for_team(&self);

            self.treasury = self.treasury + staff_price as i32;
        }

        Ok(new_staff_quantity)
    }

    pub fn position_number_under_contract(&self, position: &Position) -> u8 {
        let mut position_number_under_contract = 0;

        for (_, player) in self.players.iter() {
            if player.position.eq(position) {
                position_number_under_contract += 1;
            }
        }

        position_number_under_contract
    }

    pub fn big_men_number_under_contract(&self) -> Result<u8, Error> {
        let mut big_men_number_under_contract = 0;

        for (_, player) in self.players.iter() {
            let position_definition = player
                .position_definition()
                .ok_or(Error::PositionNotDefined)?;

            if position_definition.is_big_man {
                big_men_number_under_contract += 1;
            }
        }

        Ok(big_men_number_under_contract)
    }

    pub fn buy_player(
        &mut self,
        player_to_buy: (i32, Player),
    ) -> Result<Option<(i32, Player)>, Error> {
        let (number, player) = player_to_buy;

        if self.can_buy_position(&player.position) {
            self.treasury -= player.value()? as i32;
            self.players.push((number, player.clone()));
            Ok(Some((number, player)))
        } else {
            Ok(None)
        }
    }

    pub fn buy_position(&mut self, position_to_buy: &Position) -> Result<(i32, Player), Error> {
        if self.remaining_available_players_number() <= 0 {
            return Err(Error::TooMuchPlayers);
        }

        for position in self
            .roster_definition()
            .ok_or(Error::RosterNotExist)?
            .positions
        {
            if position.eq(position_to_buy) {
                let position_definition = position
                    .definition(self.version, self.roster)
                    .ok_or(Error::PositionNotDefined)?;
                let position_cost = position_definition.cost;
                let max_big_men = self
                    .roster_definition()
                    .ok_or(Error::RosterNotExist)?
                    .maximum_big_men_quantity;

                if self.treasury < position_cost as i32 {
                    return Err(Error::TreasuryExceeded);
                }

                if self.position_number_under_contract(&position)
                    >= position_definition.maximum_quantity
                {
                    return Err(Error::PositionMaxExceeded);
                }

                if position_definition.is_big_man
                    && self.big_men_number_under_contract()? >= max_big_men
                {
                    return Err(Error::TooMuchBigMen);
                }

                let player_to_buy = Player::new(self.version, *position_to_buy, self.roster);
                let number = 0;

                self.players.push((number, player_to_buy.clone()));

                self.treasury = self.treasury - position_cost as i32;

                return Ok((number, player_to_buy));
            }
        }

        Err(Error::PositionNotInRoster)
    }

    pub fn can_buy_player(&self) -> bool {
        self.positions_buyable()
            .iter()
            .filter(|&(_, _, buyable)| *buyable)
            .count()
            > 0
    }

    pub fn can_buyout_player(&self, player: &Player) -> bool {
        !player.is_captain
            || player.injuries.contains(&Injury::HeadInjury)
            || player.injuries.contains(&Injury::BrokenArm)
            || player.injuries.contains(&Injury::Dead)
            || player.injuries.contains(&Injury::DislocatedHip)
            || player.injuries.contains(&Injury::DislocatedShoulder)
            || player.injuries.contains(&Injury::NeckInjury)
            || player.injuries.contains(&Injury::SmashedKnee)
    }

    pub fn can_buy_position(&self, position_to_buy: &Position) -> bool {
        self.positions_buyable()
            .iter()
            .filter(|&(position, _, buyable)| position.eq(position_to_buy) && *buyable)
            .count()
            > 0
    }

    pub fn positions_buyable(&self) -> Vec<(Position, u32, bool)> {
        let mut positions_buyable: Vec<(Position, u32, bool)> = Vec::new();

        if self.remaining_available_players_number() > 0 {
            if let Some(roster_definition) = self.roster_definition() {
                for position in roster_definition.positions {
                    if let Some(position_definition) =
                        position.definition(self.version, self.roster)
                    {
                        let position_cost = position_definition.cost;
                        let max_big_men = roster_definition.maximum_big_men_quantity;

                        let position_cost_is_ok = self.treasury >= position_cost as i32;

                        let position_number_is_ok = self.position_number_under_contract(&position)
                            < position_definition.maximum_quantity;

                        let big_men_number_is_ok = !position_definition.is_big_man
                            || (position_definition.is_big_man
                                && self.big_men_number_under_contract().unwrap_or(max_big_men)
                                    < max_big_men);

                        let position_buyable =
                            position_cost_is_ok && position_number_is_ok && big_men_number_is_ok;

                        if position_number_is_ok && big_men_number_is_ok {
                            positions_buyable.push((position, position_cost, position_buyable));
                        }
                    }
                }
            }
        }

        positions_buyable
    }

    pub fn players_value(&self) -> Result<u32, Error> {
        let mut players_value = 0;

        for (_, player) in self.players.iter() {
            players_value += player.value()?;
        }

        Ok(players_value)
    }

    pub fn players_current_value(&self) -> Result<u32, Error> {
        let mut players_value = 0;

        for (_, player) in self.players.iter() {
            players_value += player.current_value()?;
        }

        Ok(players_value)
    }

    pub fn player_by_id(&self, player_id: i32) -> Option<(i32, Player)> {
        self.players
            .iter()
            .find(|(_, player)| player_id.eq(&player.id))
            .and_then(|player| Some(player.clone()))
    }

    pub fn update_player_number(&mut self, player_id: i32, player_number: i32) {
        for (number, player) in self.players.iter_mut() {
            if player.id.eq(&player_id) {
                *number = player_number;

                return;
            }
        }
    }

    pub fn number_of_players(&self) -> u8 {
        self.players.len() as u8
    }

    pub fn number_of_available_players(&self) -> u8 {
        self.available_players().len() as u8
    }

    pub fn available_players(&self) -> Vec<(i32, Player)> {
        let mut available_players: Vec<(i32, Player)> = Vec::new();

        for (number, player) in self.players.iter() {
            if player.available() {
                available_players.push((number.clone(), player.clone()));
            }
        }

        available_players
    }

    pub fn captain_count(&self) -> usize {
        self.players
            .iter()
            .filter(|(_, player)| player.is_captain)
            .count()
    }

    pub fn can_player_be_captain(&self, player: &Player) -> bool {
        if let (Some(roster_definition), Some(player_position_definition)) =
            (self.roster_definition(), player.position_definition())
        {
            roster_definition
                .special_rules
                .contains(&SpecialRule::TeamCaptain)
                && self.captain_count() == 0
                && !player_position_definition.is_big_man
        } else {
            false
        }
    }

    pub fn sort_players_by_number(&self) -> Vec<(i32, Player)> {
        let mut sorted_players = self.players.clone();
        sorted_players.sort_by(|(number_a, _), (number_b, _)| number_a.cmp(number_b));
        sorted_players
    }

    pub fn min_players_id(&self) -> Option<i32> {
        let mut sorted_players = self.players.clone();
        sorted_players.sort_by(|(_, player_a), (_, player_b)| player_b.id.cmp(&player_a.id));
        sorted_players.pop().and_then(|(_, player)| Some(player.id))
    }

    pub fn can_have_resurrected_player(&self) -> bool {
        let Some(roster_definition) = self.roster_definition() else {
            return false;
        };

        roster_definition
            .special_rules
            .contains(&SpecialRule::MastersOfUndeath)
    }

    pub fn add_resurrected_player(
        &mut self,
        number: i32,
        position: Option<Position>,
    ) -> Result<Player, Error> {
        let roster_definition = self.roster_definition().ok_or(Error::RosterNotExist)?;

        let default_position = roster_definition.default_journeyman_position.clone();

        let position = match position {
            None => default_position,
            Some(position) => {
                if roster_definition.positions.contains(&position) {
                    position
                } else {
                    default_position
                }
            }
        };

        let player = Player::new(self.version, position, self.roster);

        self.players.push((number, player.clone()));

        Ok(player)
    }

    pub fn can_buy_journeyman(&self) -> bool {
        let Some(roster_definition) = self.roster_definition() else {
            return false;
        };

        self.can_buy_position(&roster_definition.default_journeyman_position)
    }

    pub fn possible_journeyman_positions(&self) -> Vec<Position> {
        let mut possible_journeyman_positions = Vec::new();

        if let Some(roster_definition) = self.roster_definition() {
            for position in roster_definition.positions {
                if position
                    .definition(self.version, self.roster)
                    .map(|pd| pd.maximum_quantity)
                    .unwrap_or(0)
                    > 10
                {
                    possible_journeyman_positions.push(position);
                }
            }
        }

        possible_journeyman_positions
    }

    pub fn buy_journeyman(
        &mut self,
        journeyman: (i32, Player),
        position: Option<Position>,
    ) -> Result<Option<(i32, Player)>, Error> {
        let (number, mut player_to_buy) = journeyman;

        let default_position = self
            .roster_definition()
            .ok_or(Error::RosterNotExist)?
            .default_journeyman_position;

        player_to_buy.position = position.unwrap_or(default_position);

        self.buy_player((number, player_to_buy))
    }

    pub fn add_journeyman_with_number(&mut self, team_number: i32) -> Player {
        let player = Player::new_journeyman(
            self.min_players_id().unwrap_or(0) - 1,
            self.version,
            self.roster,
        );
        self.players.push((team_number, player.clone()));

        player
    }

    pub fn journeymen_number(&self) -> u8 {
        self.available_players()
            .iter()
            .filter(|(_, player)| matches!(player.player_type, PlayerType::Journeyman))
            .count() as u8
    }

    pub fn stars_number(&self) -> u8 {
        self.available_players()
            .iter()
            .filter(|(_, player)| {
                matches!(player.player_type, PlayerType::Star | PlayerType::MegaStar)
            })
            .count() as u8
    }

    pub fn add_special_players_with_number(
        &mut self,
        team_number: i32,
        position: Position,
    ) -> Vec<Player> {
        let positions_for_players = position.positions_for_players();
        let mut players = Vec::with_capacity(positions_for_players.len());
        let mut id = self.min_players_id().unwrap_or(0);

        for position in positions_for_players {
            id -= 1;

            let player = Player {
                id,
                version: self.version,
                position,
                roster: self.roster,
                name: position.type_name(),
                star_player_points: 0,
                player_type: position.player_type(&self.version),
                miss_next_game: false,
                advancements: Vec::new(),
                injuries: Vec::new(),
                hatred: Vec::new(),
                is_captain: false,
            };

            self.players.push((team_number, player.clone()));
            players.push(player);
        }

        players
    }

    pub fn staff_value(&self) -> Result<u32, Error> {
        let mut staff_value = 0;

        let roster_definition = self.roster_definition().ok_or(Error::RosterNotExist)?;

        for (staff, quantity) in self.staff.clone() {
            let staff_price = roster_definition
                .get_staff_information(&staff)
                .ok_or(Error::StaffNotInRoster)?
                .price;

            staff_value += staff_price * quantity as u32;
        }

        Ok(staff_value)
    }

    pub fn value(&self) -> Result<u32, Error> {
        Ok(self.players_value()? + self.staff_value()?)
    }

    pub fn current_value(&self) -> Result<u32, Error> {
        Ok(self.players_current_value()? + self.staff_value()?)
    }

    pub fn create_new(
        coach: Coach,
        version: Version,
        roster: Roster,
        treasury: i32,
        staff_quantities: HashMap<Staff, u8>,
        team_positions: HashMap<Position, u8>,
        dedicated_fans: u8,
        captain_position: Option<Position>,
    ) -> Result<Self, Error> {
        let mut players: Vec<(i32, Player)> = Vec::new();
        let mut number: i32 = 0;

        for (position, quantity) in team_positions {
            for i in 0..quantity {
                number += 1;

                let mut player = Player::new(version, position, roster);

                if let Some(captain_position) = captain_position {
                    if i == 0 && captain_position.eq(&position) {
                        player.is_captain = true;
                    }
                }

                players.push((number, player));
            }
        }

        let team = Team {
            id: -1,
            version,
            roster,
            name: "".to_string(),
            coach,
            treasury,
            external_logo_url: None,
            staff: staff_quantities,
            players,
            dedicated_fans,
            under_creation: true,
            in_offseason: false,
        };

        team.check_if_rules_compliant()?;

        Ok(team)
    }

    pub fn check_if_rules_compliant(&self) -> Result<(), Error> {
        if self.treasury < 0 {
            return Err(Error::TreasuryExceeded);
        }

        let roster_definition = self
            .roster
            .definition(self.version)
            .ok_or(Error::RosterNotExist)?;

        if self.dedicated_fans < roster_definition.dedicated_fans_information.initial_minimum {
            return Err(Error::NotEnoughFans);
        }

        if self.dedicated_fans > roster_definition.dedicated_fans_information.maximum {
            return Err(Error::TooMuchFans);
        }

        for (staff, staff_quantity) in self.staff.iter() {
            let roster_staff_information = roster_definition
                .get_staff_information(&staff)
                .ok_or(Error::StaffNotInRoster)?;

            if roster_staff_information.maximum < *staff_quantity {
                return Err(Error::StaffExceededMaximum);
            }
        }

        if self.number_of_players() > Team::maximum_players(&self.version) as u8 {
            return Err(Error::TooMuchPlayers);
        }

        if self.big_men_number_under_contract()? > roster_definition.maximum_big_men_quantity {
            return Err(Error::TooMuchBigMen);
        }

        for (_, player) in self.players.iter() {
            if self.position_number_under_contract(&player.position)
                > player
                    .position_definition()
                    .ok_or(Error::PositionNotDefined)?
                    .maximum_quantity
            {
                return Err(Error::PositionMaxExceeded);
            }

            if self.version.ne(&player.version) {
                return Err(Error::PlayersMustMatchTeamVersion);
            }
        }

        if self.is_drafting() {
            if self.number_of_players() < Team::minimum_players(&self.version) as u8 {
                return Err(Error::NotEnoughPlayers);
            }

            if self.dedicated_fans < roster_definition.dedicated_fans_information.initial_minimum {
                return Err(Error::NotEnoughFans);
            }
        }

        if self.under_creation {
            let expected_remaining_treasury = match self.version {
                Version::V1 | Version::V2 | Version::V3 | Version::V4 => {
                    Err(Error::UnsupportedVersion)?
                }
                Version::V5 => Ok(v5::expected_remaining_treasury_at_creation(&self)?)?,
                Version::V5S3 => Ok(v5s3::expected_remaining_treasury_at_creation(&self)?)?,
            };

            if expected_remaining_treasury != self.treasury {
                return Err(Error::IncorrectTreasury);
            }

            if self.dedicated_fans > roster_definition.dedicated_fans_information.initial_maximum {
                return Err(Error::TooMuchFans);
            }
        }

        if roster_definition
            .special_rules
            .contains(&SpecialRule::TeamCaptain)
        {
            let captain_count = self.captain_count();

            if captain_count < 1 {
                return Err(Error::CaptainMissing);
            }

            if captain_count > 1 {
                return Err(Error::TooMuchCaptains);
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::positions::Position;
    use crate::rosters::Roster;
    use crate::versions::Version;

    #[test]
    fn team_ok() {
        let mut team_a = Team {
            id: 1,
            version: Version::V5,
            roster: Roster::WoodElf,
            name: "Woodies".to_string(),
            coach: Coach {
                id: None,
                name: "Moi".to_string(),
                elo: None,
            },
            treasury: 30000,
            external_logo_url: None,
            staff: HashMap::from([
                (Staff::Apothecary, 1),
                (Staff::ReRoll, 1),
                (Staff::Cheerleader, 0),
                (Staff::AssistantCoach, 0),
            ]),
            players: vec![
                (
                    1,
                    Player::new(Version::V5, Position::WoodElfLineman, Roster::WoodElf),
                ),
                (
                    2,
                    Player::new(Version::V5, Position::WoodElfLineman, Roster::WoodElf),
                ),
                (
                    3,
                    Player::new(Version::V5, Position::WoodElfLineman, Roster::WoodElf),
                ),
                (
                    4,
                    Player::new(Version::V5, Position::WoodElfLineman, Roster::WoodElf),
                ),
                (
                    5,
                    Player::new(Version::V5, Position::WoodElfLineman, Roster::WoodElf),
                ),
                (
                    6,
                    Player::new(Version::V5, Position::WoodElfLineman, Roster::WoodElf),
                ),
                (
                    7,
                    Player::new(Version::V5, Position::WoodElfLineman, Roster::WoodElf),
                ),
                (
                    8,
                    Player::new(Version::V5, Position::Thrower, Roster::WoodElf),
                ),
                (
                    9,
                    Player::new(Version::V5, Position::Thrower, Roster::WoodElf),
                ),
                (
                    10,
                    Player::new(Version::V5, Position::Wardancer, Roster::WoodElf),
                ),
                (
                    11,
                    Player::new(Version::V5, Position::Wardancer, Roster::WoodElf),
                ),
            ],
            dedicated_fans: 4,
            under_creation: true,
            in_offseason: false,
        };

        assert!(team_a.check_if_rules_compliant().is_err());
        team_a.under_creation = false;
        team_a.check_if_rules_compliant().unwrap();
        team_a.in_offseason = true;
        team_a.check_if_rules_compliant().unwrap();

        team_a.in_offseason = false;

        assert_eq!(team_a.players[5].0, 6);
        team_a.players[5].1.id = 10;
        team_a.update_player_number(10, 50);
        assert_eq!(team_a.players[5].0, 50);
    }

    #[test]
    fn can_buyout_player() {
        let team_a = Team {
            id: 1,
            version: Version::V5S3,
            roster: Roster::Human,
            name: "Humans".to_string(),
            coach: Coach {
                id: None,
                name: "Moi".to_string(),
                elo: None,
            },
            treasury: 30000,
            external_logo_url: None,
            staff: HashMap::from([
                (Staff::Apothecary, 1),
                (Staff::ReRoll, 1),
                (Staff::Cheerleader, 0),
                (Staff::AssistantCoach, 0),
            ]),
            players: vec![
                (
                    1,
                    Player {
                        id: 1,
                        version: Version::V5S3,
                        position: Position::HumanLineman,
                        roster: Roster::Human,
                        name: "Coco".to_string(),
                        star_player_points: 0,
                        player_type: PlayerType::FromRoster,
                        miss_next_game: false,
                        advancements: vec![],
                        injuries: vec![],
                        hatred: vec![],
                        is_captain: false,
                    },
                ),
                (
                    2,
                    Player {
                        id: 2,
                        version: Version::V5S3,
                        position: Position::HumanLineman,
                        roster: Roster::Human,
                        name: "Coco".to_string(),
                        star_player_points: 0,
                        player_type: PlayerType::FromRoster,
                        miss_next_game: false,
                        advancements: vec![],
                        injuries: vec![],
                        hatred: vec![],
                        is_captain: true,
                    },
                ),
                (
                    3,
                    Player {
                        id: 3,
                        version: Version::V5S3,
                        position: Position::HumanLineman,
                        roster: Roster::Human,
                        name: "Coco".to_string(),
                        star_player_points: 0,
                        player_type: PlayerType::FromRoster,
                        miss_next_game: false,
                        advancements: vec![],
                        injuries: vec![Injury::KO],
                        hatred: vec![],
                        is_captain: true,
                    },
                ),
                (
                    4,
                    Player {
                        id: 4,
                        version: Version::V5S3,
                        position: Position::HumanLineman,
                        roster: Roster::Human,
                        name: "Coco".to_string(),
                        star_player_points: 0,
                        player_type: PlayerType::FromRoster,
                        miss_next_game: false,
                        advancements: vec![],
                        injuries: vec![Injury::BrokenArm],
                        hatred: vec![],
                        is_captain: true,
                    },
                ),
            ],
            dedicated_fans: 0,
            under_creation: false,
            in_offseason: false,
        };

        assert!(team_a.can_buyout_player(&team_a.players[0].1.clone()));
        assert!(!team_a.can_buyout_player(&team_a.players[1].1.clone()));
        assert!(!team_a.can_buyout_player(&team_a.players[2].1.clone()));
        assert!(team_a.can_buyout_player(&team_a.players[3].1.clone()));
    }
}
