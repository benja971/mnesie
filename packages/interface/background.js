// Page sans écran que l'app Android ouvre pour recevoir les fiches, app fermée.
import { android, receiveInBackground } from './phone.js';

/** @type {AndroidBridge} */ (android).received(await receiveInBackground());
