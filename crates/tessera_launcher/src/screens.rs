use crate::versions::{InstalledVersion, path_label};
use crate::{
    BG_BASALTO_DEEP, BG_DOCK, BG_PIZARRA, BORDER_PIZARRA, BORDER_SUBTLE, BRASA, BRONCE,
    LauncherApp, Message, PATINA, RADIUS_CARD, RADIUS_CTRL, TEXT_DIM, TEXT_HUESO, TEXT_MUTED,
    card_style, hairline, input_style, news, page_header, pick_list_style, pick_menu_style,
    primary_btn_style, quiet_button, secondary_btn_style, section_header,
};
use crate::{LAUNCHER_FONT, LAUNCHER_MONO};
use devand_core::ENGINE_VERSION;
use iced::font::{Font, Weight};
use iced::widget::{
    Text, button, column, container, image, pick_list, row, scrollable, space, text, text_input,
    tooltip,
};
use iced::{Alignment, Background, ContentFit, Element, Length};
use std::collections::HashSet;

pub(super) const NEWS_LIST_SCROLL: &str = "news-versions";
pub(super) const NEWS_DETAIL_SCROLL: &str = "news-release";

pub(super) fn heading<'a>(title: impl iced::widget::text::IntoFragment<'a>, size: f32) -> Text<'a> {
    text(title)
        .size(size)
        .line_height(1.2)
        .font(Font {
            weight: Weight::Semibold,
            ..LAUNCHER_FONT
        })
        .color(TEXT_HUESO)
}

impl LauncherApp {
    pub(super) fn view_play_tab(&self) -> Element<'_, Message> {
        let artwork: Element<'_, Message> = match &self.hero {
            Some(hero) => {
                let artwork = image(hero.clone())
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .content_fit(ContentFit::Cover)
                    .border_radius(iced::border::top(RADIUS_CARD));
                match self.hero_crop {
                    Some(crop) => artwork.crop(crop).into(),
                    None => artwork.into(),
                }
            }
            None => container(space::vertical())
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
        };
        let stage = container(column![artwork, self.launch_dock()].height(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .clip(true)
            .style(|_| card_style(BG_DOCK, BORDER_SUBTLE, RADIUS_CARD));

        let wordmark = image(self.tessera_wordmark.clone())
            .width(244)
            .height(46)
            .content_fit(ContentFit::Contain);
        let mut page = column![wordmark, stage].spacing(17);
        if let Some(release) = self.releases.first() {
            let latest = row![
                column![
                    text(format!(
                        "{} · {}",
                        self.label("Latest release", "Última versión"),
                        release.version
                    ))
                    .size(12)
                    .color(TEXT_MUTED),
                    text(release.headline.as_deref().unwrap_or(&release.version))
                        .size(15)
                        .color(TEXT_HUESO)
                        .width(Length::Fill),
                ]
                .spacing(4)
                .width(Length::Fill),
                button(text(self.label("Read notes  ›", "Leer notas  ›")).size(13))
                    .padding([8, 12])
                    .style(|_, status| quiet_button(status))
                    .on_press(Message::ShowRelease(0)),
            ]
            .spacing(12)
            .align_y(Alignment::Center);
            page = page.push(latest);
        }

        page.padding([24, 28])
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn launch_dock(&self) -> Element<'_, Message> {
        let choices = self.version_choices();
        let selected = choices
            .iter()
            .find(|choice| choice.root == self.config.selected)
            .or_else(|| choices.first())
            .cloned();
        let available = self.config.selected_version().map_or_else(
            || self.find_client_binary().is_some(),
            InstalledVersion::is_available,
        );
        let can_play = available && self.session.is_none();
        let play_label = if self.session.is_some() {
            self.label("Game running", "Juego en ejecución")
        } else {
            self.label("Play", "Jugar")
        };
        let mut dock = column![
            row![
                column![
                    text(self.label("Game version", "Versión del juego"))
                        .size(12)
                        .color(TEXT_MUTED),
                    pick_list(choices, selected, Message::SelectVersion)
                        .width(Length::Fill)
                        .padding([10, 12])
                        .style(|_, status| pick_list_style(status))
                        .menu_style(|_| pick_menu_style()),
                ]
                .spacing(6)
                .width(Length::Fill),
                button(
                    container(text(play_label).size(16).font(Font {
                        weight: Weight::Semibold,
                        ..LAUNCHER_FONT
                    }))
                    .center_x(Length::Fill)
                    .center_y(Length::Fill)
                )
                .width(Length::Fixed(180.0))
                .height(44)
                .on_press_maybe(can_play.then_some(Message::LaunchGame))
                .style(|_, status| primary_btn_style(status)),
            ]
            .align_y(Alignment::End)
            .spacing(14),
        ]
        .spacing(10);

        let status = if let Some(version) = &self.session {
            Some(format!(
                "{} · {}",
                self.label("Playing", "En ejecución"),
                version
            ))
        } else if !self.status_banner.is_empty() {
            Some(self.status_banner.clone())
        } else if !available {
            Some(
                self.label(
                    "Choose an available build in Installations.",
                    "Elige una versión disponible en Instalaciones.",
                )
                .to_owned(),
            )
        } else {
            None
        };
        if let Some(status) = status {
            dock = dock.push(text(status).size(12).color(if self.session.is_some() {
                PATINA
            } else {
                BRONCE
            }));
        }
        if let Some(shortcuts) = self.quick_launch() {
            dock = dock.push(shortcuts);
        }

        container(dock).padding([14, 17]).width(Length::Fill).into()
    }

    fn quick_launch(&self) -> Option<Element<'_, Message>> {
        let mut seen = HashSet::new();
        let mut items = row![
            text(self.label("Quick launch", "Acceso rápido"))
                .size(12)
                .color(TEXT_MUTED)
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let mut count = 0;
        for root in self.config.favorites.iter().chain(&self.config.recent) {
            if !seen.insert(root) {
                continue;
            }
            let (version, source) = match root {
                None if self.find_client_binary().is_some() => (
                    self.label("Local build", "Compilación local").to_owned(),
                    path_label(&self.paths.root_dir).into_owned(),
                ),
                Some(root) => {
                    let Some(installation) = self
                        .config
                        .installed
                        .iter()
                        .find(|item| item.root == *root && item.is_available())
                    else {
                        continue;
                    };
                    (installation.version.clone(), path_label(root).into_owned())
                }
                None => continue,
            };
            let marker = if self.config.favorites.contains(root) {
                "★"
            } else {
                "▸"
            };
            let quick = button(text(format!("{marker}  {version}")).size(12))
                .padding([4, 8])
                .style(|_, status| quiet_button(status))
                .on_press_maybe(
                    self.session
                        .is_none()
                        .then(|| Message::PlayVersion(root.clone())),
                );
            items = items.push(
                tooltip(quick, text(source).size(12), tooltip::Position::Top)
                    .padding(6)
                    .style(|_| card_style(BG_BASALTO_DEEP, BORDER_PIZARRA, RADIUS_CTRL)),
            );
            count += 1;
            if count == 3 {
                break;
            }
        }
        (count > 0).then(|| items.wrap().into())
    }

    pub(super) fn view_versions_tab(&self) -> Element<'_, Message> {
        let header = page_header(
            self.label("Installations", "Instalaciones"),
            button(
                text(if self.installation_form_open {
                    self.label("Cancel", "Cancelar")
                } else {
                    self.label("+ Add installation", "+ Agregar instalación")
                })
                .size(13),
            )
            .padding([9, 13])
            .on_press(Message::ToggleInstallationForm)
            .style(|_, status| secondary_btn_style(status))
            .into(),
        );
        let add = column![
            row![
                column![
                    text(self.label("Tessera folder", "Carpeta de Tessera"))
                        .size(12.0)
                        .color(TEXT_MUTED),
                    text_input(
                        self.label(
                            "Paste the full folder path",
                            "Pega la ruta completa de la carpeta"
                        ),
                        &self.version_folder
                    )
                    .on_input(Message::VersionFolderChanged)
                    .on_submit(Message::RegisterVersion)
                    .padding([9, 12])
                    .style(|_, status| input_style(status)),
                ]
                .spacing(6)
                .width(Length::FillPortion(3)),
                column![
                    text(self.label("Version (optional)", "Versión (opcional)"))
                        .size(12.0)
                        .color(TEXT_MUTED),
                    text_input("0.3.0-alpha", &self.version_number)
                        .on_input(Message::VersionNumberChanged)
                        .on_submit(Message::RegisterVersion)
                        .padding([9, 12])
                        .style(|_, status| input_style(status)),
                ]
                .spacing(6)
                .width(Length::FillPortion(1)),
                button(text(self.label("Add", "Agregar")).size(13.5).font(Font {
                    weight: Weight::Semibold,
                    ..LAUNCHER_FONT
                }))
                .padding([10, 18])
                .on_press_maybe(
                    (!self.version_folder.trim().is_empty()).then_some(Message::RegisterVersion)
                )
                .style(|_, status| primary_btn_style(status)),
            ]
            .spacing(12)
            .align_y(Alignment::End),
            text(self.label(
                "Use the folder that contains the game executable, assets and shaders.",
                "Usa la carpeta que contiene el ejecutable del juego, assets y shaders.",
            ))
            .size(12.0)
            .color(TEXT_MUTED),
        ]
        .spacing(12);

        let search = row![
            text_input(
                self.label(
                    "Search by version or folder",
                    "Buscar por versión o carpeta"
                ),
                &self.installation_query
            )
            .on_input(Message::SearchInstallations)
            .padding([9, 12])
            .width(Length::Fill)
            .style(|_, status| input_style(status)),
            button(text(self.label("All", "Todas")).size(13))
                .padding([8, 13])
                .on_press(Message::FilterFavorites(false))
                .style(|_, status| super::segment_btn_style(!self.favorites_only, status)),
            button(text(self.label("Favorites", "Favoritas")).size(13))
                .padding([8, 13])
                .on_press(Message::FilterFavorites(true))
                .style(|_, status| super::segment_btn_style(self.favorites_only, status)),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let query = self.installation_query.trim().to_lowercase();
        let mut list = column![].spacing(10).width(Length::Fill);
        let show_local = (!self.favorites_only || self.config.favorites.contains(&None))
            && (format!("v{ENGINE_VERSION}").to_lowercase().contains(&query)
                || self
                    .label("Local build", "Compilación local")
                    .to_lowercase()
                    .contains(&query)
                || path_label(&self.paths.root_dir)
                    .to_lowercase()
                    .contains(&query));
        let mut found = show_local;
        if show_local {
            list = list.push(self.version_card(None));
        }
        for installation in &self.config.installed {
            let favorite = self
                .config
                .favorites
                .iter()
                .any(|root| root.as_ref() == Some(&installation.root));
            if (!self.favorites_only || favorite)
                && (installation.version.to_lowercase().contains(&query)
                    || path_label(&installation.root)
                        .to_lowercase()
                        .contains(&query))
            {
                found = true;
                list = list.push(self.version_card(Some(installation)));
            }
        }
        if !found {
            list = list.push(
                text(if self.favorites_only && query.is_empty() {
                    self.label(
                        "Pin an installation from its options to see it here.",
                        "Fija una instalación desde sus opciones para verla aquí.",
                    )
                } else {
                    self.label(
                        "No installations match your search.",
                        "No hay instalaciones que coincidan con la búsqueda.",
                    )
                })
                .size(14)
                .color(TEXT_MUTED),
            );
        }

        let mut page = column![header].spacing(16);
        if self.installation_form_open {
            page = page.push(
                container(add)
                    .padding([14, 16])
                    .width(Length::Fill)
                    .style(|_| card_style(BG_DOCK, BORDER_SUBTLE, RADIUS_CARD)),
            );
        }
        if !self.version_status.is_empty() {
            page = page.push(text(&self.version_status).size(12.5).color(PATINA));
        } else if let Some(error) = &self.version_store_error {
            page = page.push(
                text(format!(
                    "{} {error}",
                    self.label(
                        "Could not read the installation list.",
                        "No se pudo leer la lista de instalaciones.",
                    )
                ))
                .size(12.5)
                .color(BRASA),
            );
        }
        page.push(search)
            .push(
                scrollable(list)
                    .spacing(8)
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .padding([24, 28])
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn version_card<'a>(
        &'a self,
        installation: Option<&'a InstalledVersion>,
    ) -> Element<'a, Message> {
        let (version, root, subtitle, available) = match installation {
            Some(installation) => (
                installation.version.clone(),
                Some(installation.root.clone()),
                path_label(&installation.root).into_owned(),
                installation.is_available(),
            ),
            None => (
                format!("v{ENGINE_VERSION}"),
                None,
                if self.find_client_binary().is_some() {
                    path_label(&self.paths.root_dir).into_owned()
                } else {
                    self.label(
                        "Build the local client with cargo build --workspace.",
                        "Compila el cliente local con cargo build --workspace.",
                    )
                    .to_owned()
                },
                self.find_client_binary().is_some(),
            ),
        };
        let selected = self.config.selected == root;
        let favorite = self.config.favorites.contains(&root);
        let expanded = self.version_actions.as_ref() == Some(&root);
        let title = if root.is_none() {
            self.label("Local build", "Compilación local")
        } else {
            &version
        };
        let mut title_row = row![heading(title.to_owned(), 16.5)]
            .spacing(10)
            .align_y(Alignment::Center);
        if !available {
            title_row = title_row.push(
                text(self.label("Unavailable", "No disponible"))
                    .size(12)
                    .color(BRASA),
            );
        } else if selected {
            title_row = title_row.push(
                text(self.label("Selected", "Seleccionada"))
                    .size(12)
                    .color(PATINA),
            );
        }
        if favorite {
            title_row = title_row.push(text("★").size(13).color(BRONCE));
        }

        let details = column![
            title_row,
            text(subtitle)
                .size(12.0)
                .font(LAUNCHER_MONO)
                .color(TEXT_MUTED)
                .width(Length::Fill),
        ]
        .width(Length::Fill)
        .spacing(5);

        let mut item = row![details].align_y(Alignment::Center).spacing(12);

        item = item
            .push(
                button(text(self.label("Options", "Opciones")).size(12.5))
                    .padding([8, 13])
                    .on_press(Message::ShowVersionActions(root.clone()))
                    .style(move |_, status| super::segment_btn_style(expanded, status)),
            )
            .push(
                button(text(self.label("Play", "Jugar")).size(12.5).font(Font {
                    weight: Weight::Semibold,
                    ..LAUNCHER_FONT
                }))
                .padding([8, 15])
                .on_press_maybe(
                    (available && self.session.is_none())
                        .then(|| Message::PlayVersion(root.clone())),
                )
                .style(move |_, status| {
                    if selected {
                        primary_btn_style(status)
                    } else {
                        secondary_btn_style(status)
                    }
                }),
            );
        let mut card = column![item].spacing(12);
        if expanded {
            let favorite_label = if favorite {
                self.label("Unpin favorite", "Quitar de favoritas")
            } else {
                self.label("Pin favorite", "Fijar como favorita")
            };
            let folder_available = root.as_deref().unwrap_or(&self.paths.root_dir).is_dir();
            let mut actions = row![
                button(text(favorite_label).size(12.5))
                    .padding([7, 11])
                    .on_press(Message::ToggleFavorite(root.clone()))
                    .style(|_, status| secondary_btn_style(status)),
                button(text(self.label("Open folder", "Abrir carpeta")).size(12.5))
                    .padding([7, 11])
                    .on_press_maybe(
                        folder_available.then(|| Message::OpenInstallationFolder(root.clone()))
                    )
                    .style(|_, status| secondary_btn_style(status)),
            ]
            .spacing(8);
            if let Some(index) = self
                .releases
                .iter()
                .position(|release| release.version == version)
            {
                actions = actions.push(
                    button(text(self.label("Release notes", "Notas de versión")).size(12.5))
                        .padding([7, 11])
                        .on_press(Message::ShowRelease(index))
                        .style(|_, status| secondary_btn_style(status)),
                );
            }
            if let Some(root) = root {
                actions = actions.push(
                    button(text(self.label("Remove from list", "Quitar de la lista")).size(12.5))
                        .padding([7, 11])
                        .on_press(Message::ForgetVersion(root))
                        .style(|_, status| secondary_btn_style(status)),
                );
            }
            card = card.push(hairline()).push(actions.wrap());
        }
        container(card)
            .padding([13, 14])
            .width(Length::Fill)
            .style(move |_| {
                card_style(
                    if selected { BG_DOCK } else { super::BG_BASALTO },
                    BORDER_SUBTLE,
                    RADIUS_CARD,
                )
            })
            .into()
    }

    pub(super) fn view_news_tab(&self) -> Element<'_, Message> {
        let matches: Vec<_> = self
            .releases
            .iter()
            .enumerate()
            .filter(|(_, release)| release.matches(&self.news_query))
            .collect();
        let selected = matches
            .iter()
            .find(|(index, _)| *index == self.selected_release)
            .or_else(|| matches.first());
        let searching = !self.news_query.trim().is_empty();

        let header = page_header(
            self.label("Release notes", "Novedades"),
            button(text(self.label("Web changelog ↗", "Historial web ↗")).size(13))
                .on_press(Message::OpenWebChangelog)
                .padding([8, 12])
                .style(|_, status| quiet_button(status))
                .into(),
        );

        let mut list = column![].spacing(6).width(Length::Fill);
        for &(index, release) in &matches {
            let active = selected.is_some_and(|(current, _)| *current == index);
            let mut meta_col = column![
                heading(&release.version, 14.5),
                text(&release.date)
                    .size(11.5)
                    .font(LAUNCHER_MONO)
                    .color(TEXT_DIM),
            ]
            .spacing(3)
            .width(Length::Fill);

            let current = release.is_current(ENGINE_VERSION);
            if current
                || self.config.installed.iter().any(|installation| {
                    installation.version == release.version && installation.is_available()
                })
            {
                meta_col = meta_col.push(
                    text(if current {
                        self.label("Project version", "Versión del proyecto")
                    } else {
                        self.label("Installed", "Instalada")
                    })
                    .size(10.0)
                    .font(Font {
                        weight: Weight::Semibold,
                        ..LAUNCHER_FONT
                    })
                    .color(PATINA),
                );
            }

            list = list.push(
                button(meta_col)
                    .width(Length::Fill)
                    .padding([9, 12])
                    .on_press(Message::ShowRelease(index))
                    .style(move |_, status| {
                        let mut style = quiet_button(status);
                        if active {
                            style.background = Some(Background::Color(BG_PIZARRA));
                        }
                        style
                    }),
            );
        }

        let index = scrollable(list)
            .id(NEWS_LIST_SCROLL)
            .spacing(5)
            .width(Length::Fixed(157.0))
            .height(Length::Fill);

        let content: Element<'_, Message> = if let Some((_, release)) = selected {
            row![index, self.release_details(release)]
                .spacing(18)
                .height(Length::Fill)
                .into()
        } else {
            container(
                column![
                    heading(
                        self.label("No releases found", "No se encontraron versiones"),
                        19.0
                    ),
                    text(self.label(
                        "Try a version number or a topic like audio.",
                        "Prueba un número de versión o un tema como audio."
                    ))
                    .size(13.5)
                    .color(TEXT_MUTED),
                ]
                .spacing(7),
            )
            .padding(24)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| card_style(BG_DOCK, BORDER_PIZARRA, RADIUS_CARD))
            .into()
        };

        let mut search = row![
            text_input(
                self.label(
                    "Search by version, topic or change",
                    "Buscar por versión, tema o cambio"
                ),
                &self.news_query
            )
            .on_input(Message::SearchNews)
            .padding([9, 13])
            .width(Length::Fill)
            .style(|_, status| input_style(status))
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        if searching {
            search = search.push(
                button(text(self.label("Clear search", "Borrar búsqueda")).size(12.5))
                    .on_press(Message::SearchNews(String::new()))
                    .padding([9, 14])
                    .style(|_, status| secondary_btn_style(status)),
            );
        }

        let mut page = column![header, search, content].spacing(14);
        if !self.news_status.is_empty() {
            page = page.push(text(&self.news_status).size(12.5).color(BRONCE));
        }

        page.padding([24, 28])
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn release_details<'a>(&self, release: &'a news::Release) -> Element<'a, Message> {
        let mut meta_row = row![
            text(&release.version)
                .font(LAUNCHER_MONO)
                .size(13)
                .color(PATINA),
            text(&release.date)
                .size(12.0)
                .font(LAUNCHER_MONO)
                .color(TEXT_MUTED),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        if let Some(stage) = &release.stage {
            meta_row = meta_row.push(text(stage).size(12).color(BRONCE));
        }
        if let Some(commit) = &release.commit {
            meta_row = meta_row.push(text(commit).size(11.5).font(LAUNCHER_MONO).color(TEXT_DIM));
        }

        let mut article = column![
            meta_row,
            heading(
                release
                    .headline
                    .as_deref()
                    .unwrap_or_else(|| self.label("Release notes", "Notas de versión")),
                25.0,
            ),
        ]
        .spacing(12);

        if let Some(summary) = &release.summary {
            article = article.push(text(summary).size(15).line_height(1.42).color(TEXT_MUTED));
        }

        for section in &release.sections {
            let mut changes = column![].spacing(10);
            if !section.title.is_empty() {
                changes = changes.push(section_header(&section.title));
            }
            for change in &section.changes {
                let mut detail = column![heading(&change.title, 15.0)]
                    .spacing(3)
                    .width(Length::Fill);
                if !change.detail.is_empty() {
                    detail = detail.push(
                        text(&change.detail)
                            .size(14.0)
                            .line_height(1.42)
                            .color(TEXT_MUTED),
                    );
                }
                changes =
                    changes.push(row![text("•").size(12.0).color(TEXT_DIM), detail].spacing(10));
            }
            article = article.push(container(changes).padding([10, 0]).width(Length::Fill));
        }

        container(
            scrollable(article)
                .id(NEWS_DETAIL_SCROLL)
                .spacing(10)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .padding([18, 20])
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| card_style(BG_DOCK, BORDER_PIZARRA, RADIUS_CARD))
        .into()
    }
}
