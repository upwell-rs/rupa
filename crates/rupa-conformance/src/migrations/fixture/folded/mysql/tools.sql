-- What the migrations of common tools look like.
CREATE TABLE `User` (
    `id` INTEGER NOT NULL AUTO_INCREMENT,
    `email` VARCHAR(191) NOT NULL,
    `role` ENUM('USER', 'ADMIN') NOT NULL DEFAULT 'USER',
    `createdAt` DATETIME(3) NOT NULL DEFAULT CURRENT_TIMESTAMP(3),

    UNIQUE INDEX `User_email_key`(`email`),
    PRIMARY KEY (`id`)
) DEFAULT CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;

create table `password_resets` (`email` varchar(255) not null, `token` varchar(255) not null, `created_at` timestamp null) default character set utf8mb4 collate 'utf8mb4_unicode_ci';
alter table `password_resets` add index `password_resets_email_index`(`email`);
create table `posts` (`id` bigint not null auto_increment primary key, `author` int not null, `created_at` timestamp null, `updated_at` timestamp null) default character set utf8mb4 collate 'utf8mb4_unicode_ci' engine = InnoDB;
alter table `posts` add constraint `posts_author_foreign` foreign key (`author`) references `User` (`id`) on delete cascade;
alter table `posts` add unique `posts_author_unique`(`author`, `created_at`);

-- next
CREATE TABLE `app_choice` (`id` bigint AUTO_INCREMENT NOT NULL PRIMARY KEY, `choice_text` varchar(200) NOT NULL, `votes` integer NOT NULL);
ALTER TABLE `app_choice` ADD COLUMN `question_id` integer DEFAULT 0 NOT NULL;
ALTER TABLE `app_choice` ALTER COLUMN `question_id` DROP DEFAULT;
ALTER TABLE `app_choice` ADD CONSTRAINT `app_choice_question_id_fk` FOREIGN KEY (`question_id`) REFERENCES `User` (`id`);
ALTER TABLE `app_choice` ADD CONSTRAINT `votes_check` CHECK (`votes` >= 0);
ALTER TABLE `app_choice` DROP CHECK `votes_check`, CHANGE `votes` `count` varchar(255) NULL;

-- next
CREATE TABLE `schema_info` (`version` varchar(255) NOT NULL PRIMARY KEY);
INSERT INTO `schema_info` (version) VALUES ('1'), ('2');
ALTER TABLE `User` ADD COLUMN `name` VARCHAR(191) NULL, MODIFY `role` ENUM('USER', 'ADMIN', 'OWNER') NOT NULL DEFAULT 'USER';
ALTER TABLE `posts` DROP FOREIGN KEY `posts_author_foreign`;
DROP INDEX `posts_author_unique` ON `posts`;
ALTER TABLE `posts` RENAME TO `Post`;
CREATE INDEX `Post_created_at_idx` ON `Post`(`created_at` DESC);
DROP TABLE `password_resets`;
