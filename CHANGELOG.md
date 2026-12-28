## Unreleased

**Cypherpunk:**

### Notes
The Zcash address the device shows for receiving has changed form. It is now the ZIP 316 Revision 2 shielded-only address, beginning `zu1` where it previously began `u1`, and it no longer carries a transparent receiver, so payments to it must be shielded. Wallets that do not understand the Revision 2 encoding will not accept this address.

### What's new

1. Added support for Zcash transparent multi-sig wallets, following ZIP 48. Share this device's key with a coordinator — as a QR code for it to scan, or as text to copy — import wallets by scanning their BIP 389 descriptors, manage the ones you have imported, then review and sign P2SH spends from them. Reviewing a spend shows the wallet’s policy, how many signatures it already carries, and the wallet’s first receive address, so the wallet being spent from can be checked against the one the group published. An output paying a wallet is shown as change only when the spend also takes an input from it, so a wallet you have not checked against the coordinator cannot present somebody else’s output as your change.
2. Zcash can be switched between mainnet and testnet, under Receive → ⋯ → Network. The status bar shows a badge while testnet is selected, the choice survives a reboot, and multi-sig wallets are listed only for the network they were imported on.
3. A Zcash multi-sig spend can be reviewed and signed without importing its wallet first, when the PCZT carries the wallet’s descriptor. Nothing is stored, and because there is no imported wallet to name, the receive address on the review screen is what tells you which wallet is being spent from. The descriptor is not taken on trust: the device rebuilds every script the spend asks it to sign and refuses the spend unless the descriptor accounts for all of them, so a PCZT naming the wrong wallet cannot stand in for the right one.

### Improvements

1. A Zcash transaction the device cannot sign is refused with the reason, where one naming an unsupported signature hash type previously aborted instead.
2. A Zcash transaction the device rejects as malformed says what is wrong with it, naming the recipient address when that is at fault, where it previously showed only a generic error.


## 4.0.6 (2026-12-22)

**Web3:**

### Improvements

1. Support Zcash NU8
2. Improved Aptos transaction parsing
3. Improved IOTA transaction parsing
4. Improved ETH transaction parsing
5. Improved screen display

### Bug Fixes

1. Fixed an issue that prevented certain Solana transactions from being signed
2. Fixed an occasional SD card update failure

**Cypherpunk:**

### Improvements

1. Support Zcash NU8
2. Improved Zcash shielded address verification
3. Improved Zcash transaction signing speed
4. Improved screen display

### Bug Fixes

1. Fixed an occasional SD card update failure


**BTC Only:**

### Improvements

1. Improved screen display

### Bug Fixes

1. Fixed an occasional SD card update failure


## 4.0.2(2026-11-24)

**Web3:**

Improved system stability.

**Cypherpunk:**

Improved system stability.

**BTC Only:**

Improved system stability.


## 4.0.0(2026-11-13)

**Web3:**

Security Enhancement

**Cypherpunk:**

Security Enhancement

**BTC Only:**

Security Enhancement


## 3.2.2(2026-11-10)

**Web3:**

### Fixed

1. Support Zcash NU7

**Cypherpunk:**

### Fixed

1. Support Zcash NU7


## 3.2.0(2026-10-21)

**Web3:**

### Improvements

1. Improved UI performance

**Cypherpunk:**

### Improvements

1. Improved UI performance

**BTC Only:**

### Improvements

1. Improved UI performance


## 3.1.4(2026-10-15)

**Web3:**

### Improvements

1. Optimized SOL transaction parsing
2. Optimized TRON transaction parsing
3. Updated Keeper wallet icon and name
4. Improved the wallet setup flow

**Cypherpunk:**

### What’s New

1. Added Zcash shielded address verification

### Improvements

1. Improved the wallet setup flow

**BTC Only:**

### Improvements

1. Improved the wallet setup flow


## 3.1.2 (2026-10-9)

**Web3:**

### What's New

Added support for wallet migration via USB connection to Core Extension.
If you need to migrate your  AVAX wallet and assets, please contact the Core Wallet team to obtain the beta extension.


## 3.1.0 (2026-09-10)

**Web3:**


### What’s New

1. Improved the initial setup process with new firmware update and secure backup reminders

### Improvements

1. Optimized IOTA transaction parsing
2. Optimized ADA transaction parsing
3. Displayed the Sub-Account Path by default for SOL
4. Removed the Core Wallet connection entry
5. Optimized USB functionality
6. Enhanced security policies


**CYPHERPUNK:**

### What’s New

1. Improved the initial setup process with new firmware update and secure backup reminders

### Improvements

1. Enhanced security policies




**BTC-ONLY:**


### What’s New

1. Improved the initial setup process with new firmware update and secure backup reminders

### Improvements

1. Enhanced security policies

## 3.0.8 (2026-09-15)

**Web3:**

### What's new
1. Added support for Solana v1 transactions


## 3.0.6 (2026-09-14)

**Web3:**

### What's new
1. Added support for Solana v1 transactions

## 3.0.4 (2026-08-10)

**Web3:**

### What's new

1. Added support for Solana CLI
2. Supported managing BTC and ADA assets using Lace Wallet

### Improvements

1. Optimized transaction parsing

**Cypherpunk:**

### Improvements

1. Optimized transaction parsing

**BTC Only:**

### Improvements

1. Optimized transaction parsing

## 3.0.2 (2026-07-24)

**Cypherpunk:**

### Notes
This release is intended solely to support the Zcash Ironwood upgrade and is only compatible with the Cypherpunk edition. Unless you require support for the Ironwood upgrade, we recommend that you do not upgrade. Please note that once upgraded, you cannot downgrade to the 3.0.0 Multi-Coin or BTC-Only firmware. If you install this release by mistake, you will need to wait for a future firmware release before switching back.

### Added
1. Added support for the Zcash Ironwood upgrade.
2. Added support for batch PCZT signing for Zcash.


## 3.0.0 (2026-07-20)

**Web3:**

### Improvements

1. Improved the "Forgot Passcode" flow and passcode strength validation
2. Enhanced security policies
3. Optimized AR-related calculation logic

**Cypherpunk:**

### Improvements

1. Improved the "Forgot Passcode" flow and passcode strength validation
2. Enhanced security policies

**BTC Only:**

### Improvements

1. Improved the "Forgot Passcode" flow and passcode strength validation
2. Enhanced security policies



## 2.5.0(2026-6-29)

**Web3:**

### Improvements
1. Improved Dice Roll Entropy Validation
2. Improved Unlock Passcode Verification
3. Improved TON transaction UI

**BTC Only:**


### Improvements
1. Improved Dice Roll Entropy Validation
2. Improved Unlock Passcode Verification

**Cypherpunk:**

### What's new
1. Supported managing ZEC via Vizor

### Improvements
1. Improved Dice Roll Entropy Validation
2. Improved Unlock Passcode Verification


## 2.4.6 (2026-6-12)

**Web3:**

### What's new

1. Support babylon derive context hash call




## 2.4.4 (2026-5-27)

**Web3:**

### Improvements

1. Removed the Leap Wallet connection entry


**Cypherpunk:**


### What's new

1. Added support for Zcash using SLIP39 33-word Shamir Backup

### Bug Fixes

1. Fixed loading issue on the device verification screen





## 2.4.2(2026-4-23)

**Web3:**

### What's new

1.  Supported managing TRON via NuFi

2. Supported managing Native SOL via Keystone Nexus

### Improvements

1. Removed TON-only wallet support. (Please ensure all assets in your TON-only wallet are transferred to the default multi-coin wallet address before updating.)

2. Improved BTC transaction parsing

3. Improved SUI transaction parsing

4. Improved TRON swap transaction parsing

5. Improved Core wallet transaction parsing

6. Updated Keplr wallet icon



**BTC Only:**

### Improvements

1. Improved BTC transaction parsing



**Cypherpunk:**

### Improvements

1. Improved BTC transaction parsing

2. Improved ZEC transaction parsing




## 2.4.0(2026-3-30)

**Web3:**

### What's new
1. Enhanced firmware upgrade security mechanisms
2. Supported X Layer transactions


**BTC Only:**

### What's new
1. Enhanced firmware upgrade security mechanisms


**Cypherpunk:**

### What's new
1. Enhanced firmware upgrade security mechanisms
### Improvements
1. Updated Zodl Wallet icon



## 2.3.10(2026-3-4)

**Web3:**


### What's new
1. Supported managing ADA via Keystone Nexus
2. Supported managing ADA via Gero Extension


**Cypherpunk:**

### Bug Fixes
1. Fixed the signing issue for shielding transparent ZEC transactions.


## 2.3.8(2026-2-9)

**Web3:**


### What's new
1. Supported managing BTC, LTC, BCH, DOGE, and TRON via Nabox
2. Supported managing BTC via BULL

**BTC Only:**


### What's new
1. Supported managing BTC via BULL
2. Added support for Spanish, Japanese, and German languages

**Cypherpunk:**


### What's new
1. Supported managing BTC via BULL




## 2.3.6(2026-1-22)

**Web3:**

### What's new
1. Supported ZEC transparent address
2. Supported managing ZEC transparent address via Keystone Nexus
### Improvements
1. Improved wallet connection stability




## 2.3.4(2026-1-6)

**Web3:**

### What's new
1. Supported LTC Native SegWit addresses
2. Supported managing LTC via Keystone Nexus
3. Supported managing SOL assets via USB connection with Jupiter Wallet extension




## 2.3.2(2025-12-24)


**Web3:**
### What's new
1. Supported managing EVM assets using Nabox Wallet
### Improvements
1. Optimized the BTC wallet connection UI
2. Optimized the BTC change output display logic
### Bug Fixes
1. Fixed message signing issue for TON-only wallets


**BTC Only:**
### Improvements
1. Optimized the BTC change output display logic


**Cypherpunk:**
### Improvements
1. Optimized the BTC change output display logic



## 2.3.0(2025-12-02)


**Web3:**

### What's new
1. Support managing BTC Taproot addresses via BlueWallet
### Improvements
1. Optimized firmware code, enhancing overall stability
2. Optimized BTC Sign Message workflow
3. Optimized SOL Squads multisig transaction parsing
### Bug Fixes
1. Fixed address path type synchronization issue for Eternl under Passphrase wallets



**BTC Only:**

### What's new
1. Support managing BTC Taproot addresses via BlueWallet
### Improvements
1. Optimized firmware code to enhance overall robustness
2. Optimized BTC Sign Message workflow


**Cypherpunk:**

### What's new
1. Support managing BTC Taproot addresses via BlueWallet
### Improvements
1. Optimized firmware code to enhance overall robustness
2. Optimized BTC Sign Message workflow



## 2.2.20 (2025-11-10)

**Web3:**

### What's new
1. Added support for parsing certain ERC20/BEP20 Token transactions

### Improvements
1. Optimized chain name display for certain EVM chains
2. Updated the Korean permit signing text

### Bug Fixes
1. Fixed signing error when signing TON transactions with large data
2. Fixed an issue when signing SOL transactions on Kamino

## 2.2.18(2025-10-27)

**Web3:**

### What's new
1. Added support for parsing DOGE transactions sent to P2SH addrresses
2. Added support for parsing DOGE PSBT
### Bug Fixes
1. Fixed BTC message signature interruption caused by colons
2. Fixed issue with certain IOTA transactions


**Cypherpunk:**

### Bug Fixes
1. Fixed an issue when generating Key Image in XMR transactions





## 2.2.16(2025-10-13)

**Web3:**

### What's new

1. Added toggle for PIN shuffle
2. Added Passphrase setup support in wallet initialization (create/import)

**BTC Only:**

### What's new
1. Added toggle for PIN shuffle
2. Added Passphrase setup support in wallet initialization (create/import)

**Cypherpunk:**

### What's new
1. Added toggle for PIN shuffle
2. Added Passphrase setup support in wallet initialization (create/import)





## 2.2.14(2025-09-18)

**Web3:**

### What's new
1. support for BSC transfers and swap on Keystone Nexus
2. Introduced randomized PIN input for enhanced security
3. Added connection entry for IOTA Wallet

### Bug fixes
1. Fixed an issue where certain ADA transactions caused the device to restart during signing





## 2.2.12(2025-09-03)

**Web3:**

### What's new
1. Support for ADA using Shamir Backup

### Bug Fixes
1. Fixed an issue with Cardano passphrase message signing
2. Improved transaction error messages




## 2.2.8(2025-08-14)

**Web3:**

### Bug Fixes
1. Fixed an issue with custom path signing


## 2.2.6(2025-08-06)

**Web3:**

### What's new
1.Compatible with the updated SLIP-39 protocol

**BTC Only:**

### What's new
1.Compatible with the updated SLIP-39 protocol

**Cypherpunk:**

### What's new
1. Support managing ZEC assets with Passphrase wallets
2. Compatible with the updated SLIP-39 protocol

### Bug Fixes
1. Fixed unexpected sleep issue after signing Zcash transactions



## 2.2.4(2025-08-04)

**Web3:**

### What's new
1. Support for XRP swap transactions via Keystone Nexus
### Bug Fixes
1. Fixed UI issue when connecting to Suiet wallet



## 2.2.2(2025-07-21)
**Web3:**

### Bug Fixes

1. Optimized slow parsing issues in certain EVM transaction scenarios.

**BTC Only:**

### Bug Fixes
1.Fixed the passphrase multi-sig support functionality.


## 2.2.0(2025-07-16)
**Web3:**

### What's new
1. Supported managing IOTA assets via Nightly Wallet

### Bug Fixes
1. Fixed an issue where the device would occasionally enter sleep mode unexpectedly
2. Fixed a bug where the battery UI did not display full charge correctly

## 2.1.8(2025-07-01)

**BTC Only:**

### What's new

1. Added support for using passphrase wallets to create and sign BTC multi-signature wallets
2. Introduced multsig wallet verify code to enhance signature validation and security



## 2.1.4(2025-06-16)

### What's New
1. Supported managing APT assets via Nightly Wallet
2. Supported managing XRP assets via Keystone Nexus Wallet

### Improvements
1. Optimized transaction parsing experience for EVM chains

### Bug Fixes
1. Fixed a bug where ADA transactions failed after importing accounts beyond the default limit in Eternl Wallet


## 2.1.2(2025-05-29)

**Web3:**

### What's new

1. Added support for swap operation via Keystone Nexus


## 2.1.0(2025-05-09)

**Web3:**

### What's new

1. Added support for managing AVAX assets via USB connection with Core Wallet
2. Added support for managing ADA/BTC assets via USB connection with NuFi Wallet
3. Added support for managing ADA assets with Medusa Wallet



## 2.0.8(2025-04-25)

**Web3:**

### Improvments
1.Stability enhancement for USB firmware upgrade communication

**BTC Only:**

### Improvments
1.Stability enhancement for USB firmware upgrade communication

**Cypherpunk:**

### Improvments
1.Stability enhancement for USB firmware upgrade communication

## 2.0.6(2025-04-14)

**Web3:**

### What's new

1. Supported managing DOGE assets using Keystone Nexus
2. Supported managing AR/AO assets using Beacon Wallet
3. Supported managing SOL/ETH assets using NuFi Wallet via USB
4. Supported managing SUI assets using Backpack Wallet
5. Added support for Cardano-HW-CLI
6. Supported BTC staking using Babylon Bitcoin Staking
7. Suppported managing assets on Neutaro and Babylon App Chain in Cosmos


### Bug Fixes

1. Fixed signing error when signing EVM transactions with large data
2. Fixed an issue when signing ADA transactions
3. Fixed device reboot issue after QR scanning on SOL


**BTC Only:**

### What's new

1. Managing BTC assets using Bitcoin-Safe Wallet




## 2.0.4-btc(2025-03-24)

**BTC Only:**

### What's new

1. Enhanced Firmware Upgrade security mechanisms
2. Added Recovery Mode Setting for user-controlled customization


## 2.0.4(2025-03-20)

**Web3:**

### What's new
1. Enhanced Firmware Upgrade security mechanisms
2. Added Recovery Mode Setting for user-controlled customization

**Cypherpunk:**

### What's new

1. Enhanced Firmware Upgrade security mechanisms
2. Added Recovery Mode Setting for user-controlled customization


## 2.0.2(2025-03-13)

**Web3:**

### What's new

1. Supported managing BTC,ETH,TRX,and certain ERC20,TRC20 assets using Keystone Nexus Wallet

### Improvements

1. Optimized transaction parsing for Safe multisig contract transaction

**Cypherpunk:**

### What's new

1. Supported managing BTC assets using BlueWallet,Sparrow,Unisat,ZEUS Wallets
2. Supported managing ZEC assets using Zashi Wallet
3. Supported managing XMR assets using Feather Wallet


## 1.8.2(2024-12-30)

### Bug Fixes  

1. Fixed the issue of long unlocking time after entering the password
2. Fixed the issue where rapidly switching the number of mnemonics during SLIP39 wallet creation caused creation failure
3. Fixed message signing errors in certain Solana scenarios



## 1.8.0(2024-12-19)

### What's new

1. Supported managing ZEC assets using Zashi Wallet



## 1.7.16(2024-12-13)

### Bug Fixes

1. Fixed device reboot issue during message signing on Solana.




## 1.7.14(2024-12-10)

### What's new

1. Increased the number of supported SOL receiving addresses to 50
2. Added support for Cardano Tag 258 transaction type, enhancing transaction compatibility and network interoperability

### Bug Fixes

1. Fixed an issue with signing LTC transactions using the OKX wallet



## 1.7.12(2024-12-03)

### What's New

1. Supported managing assets on Neutron App Chain in Cosmos

### Bug Fixes

1. Fixed device reboot issue after QR scanning with Backpack for Squads transactions


## 1.7.10(2024-11-18)


### What's new

1. Supported managing BTC assets using ZEUS Wallet
2. Supported managing COSMOS assets using Leap Wallet



## 1.7.8(2024-10-30)

### What's new

1. Added management for Permit signature permissions and implemented risk notifications for Permit/Permit2 transactions

### Improvements

1. Enhanced display for Safe multisig contract transaction parsing
2. Optimized the scrolling display of assets on the home page





## 1.7.4(2024-10-23)

### What's New

1. Supported Keplr wallet to manage COSMOS assets via USB connection
2. Supported UniSat wallet to manage BTC assets via USB connection

### Improvements

1. Optimized the text on the ERC20 token signing interface
2. Added support for TGT token transaction parsing in ERC20


## 1.7.2(2024-10-12)

### What's new

1. Supported managing SUI assets using Suiet Wallet
2. Added confirmation prompt when switching languages

### Improvements

1. Optimized transaction parsing when swapping tokens on Jupiter




## 1.7.0(2024-09-26)
### What's new

1. Supported Backpack Wallet to manage SOL and ETH assets via USB connection

### Improvements

1. Optimized USB user experience for Rabby Wallet
2. Improved experience for importing TON native seed phrase
3. Optimized battery display, battery levels now shown as bars

### Bug Fixes

1. Fixed bug causing delays when unlocking the device via PIN code
2. Fixed occasional bug when generating AR addresses
3. Fixed bug where the device occasionally failed to unlock after firmware updates


## 1.6.6(2024-08-30)

### What's new

1. Supported SPL Token transaction parsing
2. Supported Receive address status storage

### Improvements

1. Optimized transaction parsing for multi-signature asset management on Squads



## 1.6.4(2024-08-22)


### What's new

1. Supported managing SUI assets using Nightly Wallet



## 1.6.2(2024-08-20)

### What's new

1. Supported setting an NFT on SOL and ETH chains as a lock screen wallpaper
2. Supported managing RUNE assets using THORWallet




## 1.6.0(2024-08-07)

### What's new

1. Added Conway support for Cardano through Eternl Wallet
2. Added signData support for Cardano through Eternl Wallet
3. Added Catalyst support for Cardano through Eternl Wallet
4. Added support for switching Ledger/BitBox02 addresses for Cardano

### Improvements

1. Optimized UI display on some pages in the Russian language interface

### Bug Fixes

1. Fixed issue where some transactions on dedust.io could not be broadcast




## 1.5.8（2024-07-24）

### What's new

1. Multi-Coin wallet supported for TON through integration with Tonkeeper



## 1.5.6（2024-07-12）

### What's new

1. Supported parsing unknown transaction types of SOL transaction data
2. Supported managing AO assets using ArConnect Wallet
3. Supported managing XLM assets using xBull Wallet
4. Supported message signing through Sparrow Wallet

### Improvements

1. Optimized the battery percentage display issue
2. Optimized the text on some Russian pages






## 1.5.4（2024-07-04）

### What's new

1. Added support for managing SOL assets using Backpack
2. Cosmos added support for multiple accounts




## 1.5.2(2024-06-25)

### Improvements

1. Improved compatibility with new transaction formats on the SOL chain
2. Refined Spanish text details

### Bug Fixes

1. Fixed occasional black screen issue



## 1.5.0(2024-06-18)

### What's new

1. Added support for TON through integration with Tonkeeper


## 1.4.8(2024-06-03)

### What's new

1. Added support for Japanese and German system languages

### Improvements

1. Optimized transaction parsing for EVM chains

### Bug Fixes

1. Fixed device reboot issue during Cardano chain withdraw operations




## 1.4.6 (2024-05-29)

### What's new

1. Added support for Spanish system languages

### Improvements

1. Improved ERC20 token transaction analysis



## 1.4.4 (2024-05-20)

### What's new

1. Added support for Ar through integration with ArConnect wallet


## 1.4.2 (2024-05-14)

### What's new

1. Added support for managing BTC assets using UniSat Wallet

### Improvements

1. Optimized the copy on some pages


## 1.4.0 (2024-05-10)

### What's New

1. Added support for Chinese, Russian, and Korean system languages
2. Added support for managing ADA assets using Typhon Wallet
3. Added functionality to format MicroSD cards
4. Added support for creating wallets with 20-word Shamir Backup

### Improvements

1. Improved BTC transaction analysis


## 1.3.6 (2024-04-28)

### What's new

1. Added support for parsing and signing non-standard EIP712 messages

### Bug Fixes

1. Fixed an issue where certain transactions on the Dymension chain caused devices to fail signing properly
2. Corrected display content errors on devices when performing specific exchanges on the Carbon network
3. Resolved an assert error occurring in specific scenarios on the Checksum page
4. Fixed an issue where devices experienced loading problems when processing large-volume transactions on the Cardano


## 1.3.4 (2024-04-02)

### Bug Fixes

1. Fixed issue causing device errors in certain scenarios on Eternl


## 1.3.2 (2024-03-22)

### What's new

1. Added support for Dymension para-chain under the Cosmos ecosystem

### Improvements

1. Optimized display of certain upgrade notification pages
2. Improved default address display for BTC receiving

### Bug Fixes

1. Fixed issue with device rebooting in certain scenarios


## 1.3.0 (2024-02-29)

### What's new

1. Support for Taproot through Sparrow

### Improvements

1. Added a success notification page for firmware upgrades

### Bug Fixes

1. Fixed an issue where some transaction types for LTC and DASH couldn't be parsed
2. Fixed an issue where certain transaction types for ADA would cause the device to restart after parsing


## 1.2.8 (2024-01-19)

### What's new

1. Introduced the display of BTC's XPUB in the form of a QR code

### Improvements

1. Improved the presentation of Celestia chain under the Cosmos ecosystem and other parallel chains
2. Enhanced the wording in some device messages
3. Optimized the display of icons in certain status bars


## 1.2.6 (2024-01-10)

### What's new

1. Added a feature to generate seed phrases through dice rolling
2. Introduced support for Tron, Bitcoin Cash, Dash, and Litecoin

### Improvements

1. Improved the display of Cosmos and its para-chains on the coin management page

### Bug Fixes

1. Fixed the issue of device restarts caused by insufficient memory


## 1.2.4 (2023-12-21)

### What's new

1. Introduced the Checksum verification feature for firmware update via microSD cards

### Improvements

1. Optimized the feature for open-source code verification of firmware
2. Improved the wording within the device for better clarity
3. Optimized transaction decoding for ETH, Polygon, and BSC networks
4. Enhanced the user experience of fingerprint unlocking for Passphrase wallets

### Bug Fixes

1. Fixed transaction failures in specific scenarios among Cardano and COSMOS networks
2. Resolved fingerprint signature failures in specific scenarios


## 1.2.2 (2023-12-18)

### Improvements

1. Optimized battery charging logic
2. Refined text throughout the app


## 1.2.0 (2023-12-08)

### What's new

1. Added checksum for firmware

### Improvements

1. Improved responsiveness of device to click events after unlocking the screen with an inserted microSD card
2. Enhanced compatibility with microSD cards from major manufacturers (<= 512GB)
3. Optimized certain text messages

### Bug Fixes

1. Fixed an issue with incorrect Value display in the parsing of individual ERC-20 transactions
2. Resolved an issue where signing List NFT transactions on OpenSea would lead to device reboot
3. Addressed the problem of firmware upgrade failure when using a 512GB microSD card


## 1.1.4 (2023-11-24)

### What’s new

1. Added support for ADA through integration with Eternl wallet
2. Added support for connecting and signing transactions with Rabby Wallet via USB
3. Added support for managing ETH and EVM assets using imToken wallet
4. Added support for managing BTC through Sparrow wallet
5. Added support for PlatON transaction decoding on the EVM network

### Improvements

1. Enhanced readability of transaction decoding information for part of ERC20 tokens
2. Improved transaction decoding speed for XRP signatures
3. Optimized logic for incorrect device unlock password prompts
4. Various optimizations at the firmware system level and improvements in text display

### Bug Fixes

1. Fixed the issue where pressing the Enter key twice was required for the passphrase popup in the keyboard
2. Resolved the occasional device restart problem when reading ABI data from an SD card during transaction decoding


## 1.1.2 (2023-11-09)

### Features

1. Added support for XRP

### Improvement

1. Refined text throughout the app


## 1.1.0 (2023-10-31)

### Features

1. Added support for Solana blockchain
2. Added support for SUI blockchain
3. Added support for Aptos blockchain
4. Updated currency icons display
5. Improved the loading page
6. Added BTC address example display

### Improvement

1. Refined text throughout the app

### Bug Fixes

1. Fixed an issue triggered when inserting an SD card in specific scenarios
2. Improved battery curve and battery level display


## 1.0.4 (2023-10-08)

### Features

1. Implemented WebUSB upgrade support


## 1.0.0 (2023-09-26)

### Features

1. Added support for the Cosmos blockchain
2. Introduced Passphrase functionality
3. Implemented hardware self-check during startup
4. Added the ability to zoom in on QR codes
5. Enhanced QR code scanning to improve scanning speed and reliability in certain scenarios

### Bug Fixes

1. Optimized the data interface logic for transaction amounts, resulting in more accurate displays
2. Expanded the hotzone range on the wallet settings page
3. Improved the user experience with the keyboard
4. Resolved issues related to PIN code attempts exceeding specific limits
5. Addressed problems occurring when clicking on the scan code interface
6. Fixed abnormal scenarios triggered during MicroSD card upgrades


## 0.8.8 (2023-08-18)

### Features

1. Enables USB upgrade functionality
2. Supports fingerprint signature capability
3. Keyboard logic optimization

### Bug Fixes

1. Fixes placeholder error with special characters
2. Resolves currency title display issue
